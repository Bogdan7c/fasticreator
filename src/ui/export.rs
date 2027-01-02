//! Окно экспорта и единый список фоновых задач.
//!
//! Панель собирает запрос и возвращает намерения владельцу приложения. Запуск, снимок монтажа
//! и ход задач принадлежат [`ExportQueue`], а содержимое полей — [`draft`].
mod draft;
pub(super) mod form;
mod outcome;
mod unimproved;

use crate::config::AppConfig;
use crate::engine::ports::exports::FileView;
use crate::export::{ExportJobId, ExportPhase, ExportQueue, ExportRequest, ExportValidationError};
use crate::library::{ImportId, ImportQueue};
use crate::model::project::Project;
use crate::model::time::TimeRange;
use crate::theme::fonts;
use crate::theme::shape::CARD_RADIUS;
use crate::ui::notices;
use crate::widgets::button::{ButtonLook, labelled_button};
use crate::widgets::control::Availability;
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::dialog::dialog;
use draft::{ExportDraft, refusal_text};
pub use draft::{OpenedFrom, RowFile};
use egui::{CornerRadius, Frame, Id, Margin, ProgressBar, Stroke, Ui};
pub(crate) use outcome::ExportsReport;
use outcome::late_cancel_of;
use std::path::{Path, PathBuf};
use unimproved::{former_note, unimproved_text};

const DIALOG_WIDTH: f32 = 530.0;
/// Список задач не должен вытолкнуть кнопки окна за край экрана.
const TASKS_HEIGHT: f32 = 220.0;
const PROGRESS_HEIGHT: f32 = 6.0;

/// Состояние окна; в проект не записывается.
#[derive(Debug, Clone, Default)]
pub struct ExportUiState {
    open: bool,
    draft: ExportDraft,
    /// Почему экспорт не начат.
    refusal: Option<String>,
    /// Вопрос о занятых именах, который человек видел последним. Следующее нажатие — ответ на него, если это та же кнопка, и любое нажатие его гасит.
    question: Option<Question>,
    /// Вопрос, на который только что ответили. Спросят о том же месте снова — значит, файл с тех пор сменился, и об этом скажут.
    answered: Option<Question>,
    /// Видео, чем кончилось которых в прошлом кадре было видно на экране.
    in_sight: Vec<ExportJobId>,
}

/// Кто спрашивает, можно ли заменить файл.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asker {
    /// Кнопка Export: видео, собранные формой.
    Form,
    /// Кнопка Retry у этой строки.
    Row(ExportJobId),
}

#[derive(Debug, Clone)]
struct Question {
    asker: Asker,
    /// Места и какие файлы там видели, когда спрашивали.
    places: Vec<Taken>,
}

/// На что согласились этим нажатием.
#[derive(Debug, Clone, Default)]
pub struct Answer(Vec<Taken>);

impl Answer {
    /// Какой файл под этим именем согласились заменить.
    pub fn agreed(&self, file: &Path) -> Option<FileView> {
        let own = self.0.iter().find(|(known, _)| known == file);
        own.map(|(_, lies)| lies.clone())
    }
}

/// Занятое имя и файл под ним.
pub type Taken = (PathBuf, FileView);

fn names_of<'a>(places: impl IntoIterator<Item = &'a Taken>) -> Vec<String> {
    let names = places.into_iter().filter_map(|(file, _)| file.file_name());
    names
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}

impl ExportUiState {
    /// Открывает окно; `target` — предложенный файл, расширение подставит формат. `from` — что в нём открыто: пока проект тот же, прежний выбор остаётся.
    pub fn open(
        &mut self,
        project: &Project,
        from: OpenedFrom,
        target: &Path,
        range: Option<TimeRange>,
    ) {
        self.open = true;
        self.refusal = None;
        self.question = None;
        self.draft.fill(project, from, target, range);
    }

    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Что введено в форму, словами языка чужих программ. `None` — форма закрыта.
    pub fn told(&self) -> Option<protocol::window::ExportForm> {
        self.open.then(|| self.draft.told())
    }

    /// Выводит набор видео вместо одного.
    pub fn take_rows(&mut self, rows: Vec<RowFile>) {
        self.draft.take_rows(rows);
    }

    /// Папка набора выбрана в системном окне.
    pub fn set_folder(&mut self, folder: &Path) {
        self.draft.output = folder.to_string_lossy().into_owned();
        self.question = None;
        self.refusal = None;
    }

    /// Предлагает этот файл. Согласия заменить то, что там лежит, в этом нет.
    pub fn set_output(&mut self, file: &Path) {
        self.draft.set_output(file);
        self.question = None;
        self.refusal = None;
    }

    /// Файл уже был, когда его выбрали в системном окне, и о замене оно спросило само. `lies` — каким он был в миг ответа.
    pub fn agree_to_replace(&mut self, file: &Path, lies: FileView) {
        // Дописанное расширение даёт другой файл, и про него ещё никто не спрашивал.
        let is_same = Path::new(&self.draft.output) == file;
        self.question = is_same.then(|| Question {
            asker: Asker::Form,
            places: vec![(file.to_owned(), lies)],
        });
    }

    /// Нажали кнопку. Согласием это будет, только если последний вопрос задала она же; а вопрос на этом кончается в любом случае.
    pub fn answer(&mut self, asker: Asker) -> Answer {
        let question = self.question.take();
        self.answered = question.filter(|question| question.asker == asker);
        let own = self.answered.as_ref();
        Answer(
            own.map(|question| question.places.clone())
                .unwrap_or_default(),
        )
    }

    /// Имена заняты: просит подтвердить замену вторым нажатием той же кнопки. Называют все, какие заняты сейчас, и согласятся тоже на все.
    pub fn ask_to_replace(&mut self, asker: Asker, places: Vec<Taken>) {
        let button = match asker {
            Asker::Form => "Export",
            Asker::Row(_) => "Retry",
        };
        let asked = self.answered.take().filter(|own| own.asker == asker);
        let asked = asked.map(|own| own.places).unwrap_or_default();
        let is_changed = |(file, _): &&Taken| asked.iter().any(|(own, _)| own == file);
        let changed = names_of(places.iter().filter(is_changed));
        let names = names_of(&places);
        self.refusal = Some(match (names.as_slice(), changed.as_slice()) {
            ([name], []) => format!("{name} already exists. {button} again to replace it."),
            ([name], _) => format!(
                "{name} has changed since you were asked about it. {button} again to replace the new file."
            ),
            (several, []) => {
                let names = several.join(", ");
                format!("These files already exist: {names}. {button} again to replace them.")
            }
            (several, changed) => format!(
                "These files already exist: {}. Changed since you were asked: {}. {button} again to replace them.",
                several.join(", "),
                changed.join(", ")
            ),
        });
        self.question = Some(Question { asker, places });
    }

    /// Видео, чем кончилось которых человек только что видел.
    pub fn in_sight(&self) -> &[ExportJobId] {
        &self.in_sight
    }

    /// Эти файлы уже пишет другое видео. Называют все, а у набора — и строки таблицы: иначе искать пришлось бы самому.
    pub fn refuse_same_files(&mut self, files: &[PathBuf]) {
        let names = files.iter().map(|file| {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            match self.draft.row_of(file) {
                Some(row) => format!("{name} (row {})", row + 1),
                None => name.into_owned(),
            }
        });
        let names: Vec<_> = names.collect();
        self.refuse_because(match names.as_slice() {
            [] => refusal_text(ExportValidationError::AlreadyExporting),
            [name] => format!("{name} is already being exported. Choose another name."),
            several => format!(
                "These files are already being exported: {}. Choose other names or another folder.",
                several.join(", ")
            ),
        });
    }

    pub fn refuse(&mut self, error: ExportValidationError) {
        self.refuse_because(refusal_text(error));
    }

    /// Выбранного формата кадра в проекте больше нет: не начинают ничего, а список кадров собирают заново, чтобы человек выбрал.
    pub fn refuse_gone_frame(&mut self, project: &Project) {
        self.draft.drop_gone_frames(project);
        self.refuse_because(FRAME_IS_GONE.to_owned());
    }

    /// Экспорт не начат по причине, которой форма не знает: её слова уже подобраны.
    pub fn refuse_because(&mut self, text: String) {
        self.refusal = Some(text);
        // Вопроса больше не видно, и отвечать не на что.
        self.question = None;
    }

    /// Экспорт принят: разрешение на замену было одноразовым.
    pub fn accept(&mut self) {
        self.refusal = None;
        self.question = None;
    }
}

const FRAME_IS_GONE: &str =
    "The chosen frame format no longer exists. Check the frames and export again.";

/// Намерения окна экспорта и его списка задач.
#[derive(Debug, Clone, PartialEq)]
pub enum ExportUiAction {
    /// По одному файлу на каждый выбранный формат кадра.
    Start(Vec<ExportRequest>),
    /// Открыть системное окно сохранения.
    ChooseFile {
        suggested: PathBuf,
    },
    /// Выбрать папку для набора видео.
    ChooseFolder,
    RetryExport(ExportJobId),
    CancelExport(ExportJobId),
    CancelImport(ImportId),
    RetryImport(ImportId),
}

/// Что окно читает в одном кадре.
pub(crate) struct ExportUiView<'a> {
    pub(crate) project: &'a Project,
    pub(crate) exports: &'a ExportQueue,
    pub(crate) imports: &'a ImportQueue,
}

/// Рисует окно поверх всех панелей и возвращает его намерения.
pub(crate) fn show(
    ui: &mut Ui,
    state: &mut ExportUiState,
    config: &AppConfig,
    view: ExportUiView<'_>,
) -> Vec<ExportUiAction> {
    state.in_sight.clear();
    if !state.is_open() {
        return Vec::new();
    }
    let mut actions = Vec::new();
    let mut in_sight = Vec::new();
    let modal = dialog(Id::new("export_dialog"), config).show(ui.ctx(), |body| {
        body.set_width(DIALOG_WIDTH);
        body.label(fonts::strong("Export", 16.0, config.theme.text_primary));
        body.add_space(10.0);
        form::show(body, &mut state.draft, config, view.project, &mut actions);
        body.add_space(10.0);
        if let Some(note) = former_note(view.project) {
            body.colored_label(config.theme.conflict, note);
            body.add_space(6.0);
        }
        if let Some(refusal) = &state.refusal {
            body.colored_label(config.theme.conflict, refusal);
            body.add_space(6.0);
        }
        buttons(body, state, config, view.project, &mut actions);
        tasks(body, config, &view, (&mut actions, &mut in_sight));
    });
    // Свёрнутому окну кадры иногда рисуют, но на экране их нет.
    let is_shown = ui.input(|input| input.viewport().visible() != Some(false));
    if is_shown {
        state.in_sight = in_sight;
    }
    // Escape закрывает окно, начатый экспорт продолжается. Промах мышью мимо окна
    // его не закрывает: пропало бы всё, что уже введено.
    if modal.should_close() && !modal.backdrop_response.clicked() {
        state.open = false;
    }
    actions
}

fn buttons(
    ui: &mut Ui,
    state: &mut ExportUiState,
    config: &AppConfig,
    project: &Project,
    actions: &mut Vec<ExportUiAction>,
) {
    ui.horizontal(|row| {
        if secondary_button(row, "Close", config).clicked() {
            state.open = false;
        }
        row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |right| {
            let label = match state.draft.rows.len() {
                0 | 1 => "Export video".to_owned(),
                count => format!("Export {} videos", count * state.draft.chosen().len()),
            };
            if button(right, &label, ButtonLook::Accent, config)
                .leads_to(&["export.video"])
                .clicked()
            {
                match state.draft.requests(project) {
                    Ok(requests) => actions.push(ExportUiAction::Start(requests)),
                    Err(refusal) => state.refuse_because(refusal),
                }
            }
        });
    });
}

/// Импорт и экспорт в одном списке. Пустой список окно не занимает.
fn tasks(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ExportUiView<'_>,
    (actions, in_sight): (&mut Vec<ExportUiAction>, &mut Vec<ExportJobId>),
) {
    if view.exports.jobs().is_empty() && view.imports.jobs().is_empty() {
        return;
    }
    ui.add_space(14.0);
    ui.separator();
    ui.add_space(6.0);
    ui.label(fonts::strong(
        "Background tasks",
        12.5,
        config.theme.text_primary,
    ));
    ui.add_space(6.0);
    egui::ScrollArea::vertical()
        .max_height(TASKS_HEIGHT)
        // Окно растёт вслед за списком. Без этого он ужимался до высоты прошлого кадра
        // и прятал полосу прогресса.
        .min_scrolled_height(TASKS_HEIGHT)
        .show(ui, |list| {
            show_export_tasks(list, config, view.exports, (actions, in_sight));
            show_import_tasks(list, config, view.imports, actions);
        });
}

/// Показываем import в том же row-contract, что и export jobs.
fn show_import_tasks(
    ui: &mut Ui,
    config: &AppConfig,
    imports: &ImportQueue,
    actions: &mut Vec<ExportUiAction>,
) {
    for job in imports.jobs() {
        task_row(
            ui,
            config,
            "Import analysis",
            job.name(),
            import_phase(job),
            None,
            |row| {
                if job.is_probing() && secondary_button(row, "Cancel", config).clicked() {
                    actions.push(ExportUiAction::CancelImport(job.id()));
                }
                if job.failure().is_some() && secondary_button(row, "Retry", config).clicked() {
                    actions.push(ExportUiAction::RetryImport(job.id()));
                }
            },
        );
    }
}

fn show_export_tasks(
    ui: &mut Ui,
    config: &AppConfig,
    exports: &ExportQueue,
    (actions, in_sight): (&mut Vec<ExportUiAction>, &mut Vec<ExportJobId>),
) {
    // Последний экспорт сверху: ради него окно обычно и открывают.
    for job in exports.jobs().iter().rev() {
        let request = job.snapshot().request();
        let title = request.output.file_name().unwrap_or_default();
        let detail = format!(
            "{} · {} · {}",
            request.frame_size.label(),
            request.format.label(),
            request.quality.label(),
        );
        let (mut phase, progress) = export_phase(job.phase());
        if *job.phase() == ExportPhase::Succeeded {
            // Список на виду, и строка говорит сама: отмена опоздала, файл уже на месте.
            if let Some(late) = late_cancel_of(&title.to_string_lossy(), job.late_cancel()) {
                phase = format!("{phase}. The cancel came too late: {late}.");
            }
            if let Some(left) = unimproved_text(&job.unimproved()) {
                phase = format!("{phase}. {left}");
            }
        }
        let is_in_sight = task_row(
            ui,
            config,
            &title.to_string_lossy(),
            &detail,
            &phase,
            progress,
            |row| match job.phase() {
                ExportPhase::Queued | ExportPhase::Running { .. } => {
                    let cancel = secondary_button(row, "Cancel", config);
                    if cancel.leads_to(&["job.cancel"]).clicked() {
                        actions.push(ExportUiAction::CancelExport(job.id()));
                    }
                }
                ExportPhase::Failed(_) | ExportPhase::Cancelled => {
                    let retry = secondary_button(row, "Retry", config);
                    if retry.leads_to(&["export.retry"]).clicked() {
                        actions.push(ExportUiAction::RetryExport(job.id()));
                    }
                }
                ExportPhase::Cancelling | ExportPhase::Succeeded => {}
            },
        );
        if is_in_sight && !job.phase().is_unfinished() {
            in_sight.push(job.id());
        }
    }
}

fn export_phase(phase: &ExportPhase) -> (String, Option<f32>) {
    match phase {
        ExportPhase::Queued => ("Waiting for its turn".to_owned(), None),
        ExportPhase::Running { progress } => {
            let percent = (progress * 100.0).floor();
            (format!("Exporting · {percent:.0}%"), Some(*progress))
        }
        ExportPhase::Cancelling => ("Cancelling…".to_owned(), None),
        ExportPhase::Succeeded => ("Exported".to_owned(), None),
        ExportPhase::Failed(reason) => {
            let reason = notices::helper_failure_text(reason);
            (format!("Failed. {reason}"), None)
        }
        ExportPhase::Cancelled => ("Cancelled".to_owned(), None),
    }
}

/// Единое представление всех длительных задач: title, detail, phase, один progress format и actions. Ответ — видно ли на экране, что с ней: список прокручивается, и строка бывает за его краем.
fn task_row(
    ui: &mut Ui,
    config: &AppConfig,
    title: &str,
    detail: &str,
    phase: &str,
    progress: Option<f32>,
    actions: impl FnOnce(&mut Ui),
) -> bool {
    let row = Frame::new()
        .fill(config.theme.card_bg)
        .stroke(Stroke::new(1.0, config.theme.border_control))
        .corner_radius(CornerRadius::same(CARD_RADIUS as u8))
        .inner_margin(Margin::same(10))
        .show(ui, |row| {
            let copy = row.horizontal(|line| {
                let copy = line.vertical(|copy| {
                    copy.colored_label(config.theme.text_primary, title);
                    copy.colored_label(config.theme.text_secondary, detail);
                    let phase = copy.colored_label(config.theme.text_secondary, phase);
                    // Длинная причина занимает несколько строк и целиком может не поместиться: хватит её середины.
                    copy.clip_rect().contains(phase.rect.center())
                });
                line.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
                copy.inner
            });
            if let Some(fraction) = progress {
                let bar = ProgressBar::new(fraction)
                    .desired_width(row.available_width())
                    .desired_height(PROGRESS_HEIGHT)
                    .fill(config.theme.contrast);
                row.add(bar);
            }
            copy.inner
        });
    ui.add_space(4.0);
    row.inner
}

fn import_phase(job: &crate::library::import::ImportJob) -> &'static str {
    if job.is_queued() {
        "Queued"
    } else if job.is_probing() {
        "Analysing"
    } else if job.failure().is_some() {
        "Failed"
    } else {
        "Waiting"
    }
}

fn secondary_button(ui: &mut Ui, label: &str, config: &AppConfig) -> egui::Response {
    button(ui, label, ButtonLook::Raised, config)
}

fn button(ui: &mut Ui, label: &str, look: ButtonLook, config: &AppConfig) -> egui::Response {
    labelled_button(ui, None, label, look, Availability::enabled(), config)
}
