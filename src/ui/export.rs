//! Окно экспорта и единый список фоновых задач.
//!
//! Панель собирает запрос и возвращает намерения владельцу приложения. Запуск, снимок монтажа
//! и ход задач принадлежат [`ExportQueue`], а содержимое полей — [`draft`].
mod draft;
mod form;

use crate::config::AppConfig;
use crate::export::{ExportJobId, ExportPhase, ExportQueue, ExportRequest, ExportValidationError};
use crate::library::{ImportId, ImportQueue};
use crate::model::project::Project;
use crate::model::settings::{KeepEnds, ProjectSettings};
use crate::model::time::TimeRange;
use crate::theme::fonts;
use crate::theme::shape::CARD_RADIUS;
use crate::widgets::button::{ButtonLook, labelled_button};
use crate::widgets::control::Availability;
use crate::widgets::dialog::dialog;
use draft::{ExportDraft, refusal_text};
use egui::{ComboBox, CornerRadius, Frame, Id, Margin, ProgressBar, Stroke, Ui};
use std::path::{Path, PathBuf};

const DIALOG_WIDTH: f32 = 530.0;
/// Список задач не должен вытолкнуть кнопки окна за край экрана.
const TASKS_HEIGHT: f32 = 220.0;
const PROGRESS_HEIGHT: f32 = 6.0;

/// Состояние окна; в проект не записывается.
#[derive(Debug, Clone, Default)]
pub struct ExportUiState {
    open: bool,
    draft: ExportDraft,
    show_project_settings: bool,
    /// Почему экспорт не начат.
    refusal: Option<String>,
    /// Файл, который уже есть на диске. Второе нажатие разрешает его заменить.
    replaces: Option<PathBuf>,
}

impl ExportUiState {
    /// Открывает окно; `target` — предложенный файл, расширение подставит формат.
    pub fn open(&mut self, project: &Project, target: &Path, range: Option<TimeRange>) {
        self.open = true;
        self.show_project_settings = false;
        self.refusal = None;
        self.replaces = None;
        self.draft.fill(project, target, range);
    }

    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Файл выбран в системном окне: о замене оно уже спросило само.
    pub fn set_output(&mut self, file: &Path) {
        self.draft.set_output(file);
        // Дописанное расширение даёт другой файл, и про него ещё никто не спрашивал.
        self.replaces = (Path::new(&self.draft.output) == file).then(|| file.to_owned());
        self.refusal = None;
    }

    pub fn may_replace(&self, file: &Path) -> bool {
        self.replaces.as_deref() == Some(file)
    }

    /// Файл уже есть: просит подтвердить замену вторым нажатием.
    pub fn ask_to_replace(&mut self, file: PathBuf) {
        self.refusal = Some("This file already exists. Export again to replace it.".to_owned());
        self.replaces = Some(file);
    }

    pub fn refuse(&mut self, error: ExportValidationError) {
        self.refusal = Some(refusal_text(error));
    }

    /// Экспорт принят: разрешение на замену было одноразовым.
    pub fn accept(&mut self) {
        self.refusal = None;
        self.replaces = None;
    }
}

/// Намерения окна экспорта и его списка задач.
#[derive(Debug, Clone, PartialEq)]
pub enum ExportUiAction {
    Start(ExportRequest),
    /// Открыть системное окно сохранения.
    ChooseFile {
        suggested: PathBuf,
    },
    RetryExport(ExportJobId),
    CancelExport(ExportJobId),
    CancelImport(ImportId),
    RetryImport(ImportId),
    /// Сменить настройки проекта командой документа.
    SetProjectSettings(ProjectSettings),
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
    if !state.is_open() {
        return Vec::new();
    }
    let mut actions = Vec::new();
    let modal = dialog(Id::new("export_dialog"), config).show(ui.ctx(), |body| {
        body.set_width(DIALOG_WIDTH);
        body.label(fonts::strong("Export", 16.0, config.theme.text_primary));
        body.add_space(10.0);
        form::show(body, &mut state.draft, config, view.project, &mut actions);
        if state.show_project_settings {
            project_settings(body, state, config, view.project, &mut actions);
        }
        body.add_space(10.0);
        if let Some(refusal) = &state.refusal {
            body.colored_label(config.theme.conflict, refusal);
            body.add_space(6.0);
        }
        buttons(body, state, config, view.project, &mut actions);
        tasks(body, config, &view, &mut actions);
    });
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
        let settings = if state.show_project_settings {
            "Hide project settings"
        } else {
            "Project settings…"
        };
        if secondary_button(row, settings, config).clicked() {
            state.show_project_settings = !state.show_project_settings;
        }
        row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |right| {
            if button(right, "Export video", ButtonLook::Accent, config).clicked() {
                match state.draft.request(project) {
                    Ok(request) => actions.push(ExportUiAction::Start(request)),
                    Err(refusal) => state.refusal = Some(refusal),
                }
            }
        });
    });
}

/// Записывает размер, частоту кадров и звук из формы в сам проект отдельной командой.
fn project_settings(
    ui: &mut Ui,
    state: &mut ExportUiState,
    config: &AppConfig,
    project: &Project,
    actions: &mut Vec<ExportUiAction>,
) {
    let secondary = config.theme.text_secondary;
    ui.add_space(6.0);
    ui.separator();
    form::row(ui, "Audio", config, |row| {
        form::text_field(row, &mut state.draft.sample_rate, 72.0);
        row.colored_label(secondary, "Hz");
        form::text_field(row, &mut state.draft.channels, 36.0);
        row.colored_label(secondary, "channels");
    });
    form::row(ui, "Keep ends", config, |row| {
        let current = state.draft.keep_ends;
        let mut shown = current.unwrap_or(project.settings().keep_ends());
        ComboBox::from_id_salt("keep-ends")
            .selected_text(shown.label())
            .show_ui(row, |list| {
                for choice in KeepEnds::ALL {
                    list.selectable_value(&mut shown, choice, choice.label());
                }
            });
        if shown != current.unwrap_or(project.settings().keep_ends()) {
            state.draft.keep_ends = Some(shown);
        }
        row.colored_label(secondary, "Entrance and exit keep their speed when trimmed");
    });
    ui.horizontal_wrapped(|row| {
        row.colored_label(
            secondary,
            "Make the frame size, frame rate and audio above the settings of the project itself.",
        );
        if secondary_button(row, "Apply to project", config).clicked() {
            match state.draft.project_settings(project.settings()) {
                Ok(settings) => {
                    state.refusal = None;
                    actions.push(ExportUiAction::SetProjectSettings(settings));
                }
                Err(error) => state.refusal = Some(error),
            }
        }
    });
    ui.separator();
}

/// Импорт и экспорт в одном списке. Пустой список окно не занимает.
fn tasks(
    ui: &mut Ui,
    config: &AppConfig,
    view: &ExportUiView<'_>,
    actions: &mut Vec<ExportUiAction>,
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
            show_export_tasks(list, config, view.exports, actions);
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
    actions: &mut Vec<ExportUiAction>,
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
        let (phase, progress) = export_phase(job.phase());
        task_row(
            ui,
            config,
            &title.to_string_lossy(),
            &detail,
            &phase,
            progress,
            |row| match job.phase() {
                ExportPhase::Queued | ExportPhase::Running { .. } => {
                    if secondary_button(row, "Cancel", config).clicked() {
                        actions.push(ExportUiAction::CancelExport(job.id()));
                    }
                }
                ExportPhase::Failed(_) | ExportPhase::Cancelled => {
                    if secondary_button(row, "Retry", config).clicked() {
                        actions.push(ExportUiAction::RetryExport(job.id()));
                    }
                }
                ExportPhase::Cancelling | ExportPhase::Succeeded => {}
            },
        );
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
        ExportPhase::Failed(reason) => (format!("Failed. {reason}"), None),
        ExportPhase::Cancelled => ("Cancelled".to_owned(), None),
    }
}

/// Единое представление всех длительных задач: title, detail, phase, один progress format и actions.
fn task_row(
    ui: &mut Ui,
    config: &AppConfig,
    title: &str,
    detail: &str,
    phase: &str,
    progress: Option<f32>,
    actions: impl FnOnce(&mut Ui),
) {
    Frame::new()
        .fill(config.theme.card_bg)
        .stroke(Stroke::new(1.0, config.theme.border_control))
        .corner_radius(CornerRadius::same(CARD_RADIUS as u8))
        .inner_margin(Margin::same(10))
        .show(ui, |row| {
            row.horizontal(|line| {
                line.vertical(|copy| {
                    copy.colored_label(config.theme.text_primary, title);
                    copy.colored_label(config.theme.text_secondary, detail);
                    copy.colored_label(config.theme.text_secondary, phase);
                });
                line.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
            });
            if let Some(fraction) = progress {
                let bar = ProgressBar::new(fraction)
                    .desired_width(row.available_width())
                    .desired_height(PROGRESS_HEIGHT)
                    .fill(config.theme.contrast);
                row.add(bar);
            }
        });
    ui.add_space(4.0);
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
