//! Окно экспорта и единый список фоновых задач.
//!
//! Панель собирает запрос и возвращает намерения владельцу приложения. Запуск, снимок монтажа
//! и ход задач принадлежат [`ExportQueue`], а содержимое полей — [`draft`].
mod draft;

use crate::config::AppConfig;
use crate::export::{
    ExportFormat, ExportJobId, ExportPhase, ExportQuality, ExportQueue, ExportRequest,
    ExportValidationError,
};
use crate::library::{ImportId, ImportQueue};
use crate::model::project::Project;
use crate::model::settings::ProjectSettings;
use crate::model::time::TimeRange;
use draft::{ExportDraft, format_seconds, refusal_text};
use egui::{
    Color32, ComboBox, CornerRadius, Frame, Id, Margin, Modal, ProgressBar, RichText, Stroke,
    TextEdit, Ui,
};
use std::path::{Path, PathBuf};

const DIALOG_WIDTH: f32 = 530.0;
/// Список задач не должен вытолкнуть кнопки окна за край экрана.
const TASKS_HEIGHT: f32 = 220.0;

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
    let modal = Modal::new(Id::new("export_dialog"))
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(dialog_frame(config))
        .show(ui.ctx(), |dialog| {
            dialog.set_width(DIALOG_WIDTH);
            dialog.colored_label(
                config.theme.text_primary,
                RichText::new("Export").size(16.0),
            );
            dialog.add_space(10.0);
            form(dialog, &mut state.draft, config, view.project, &mut actions);
            dialog.add_space(10.0);
            if let Some(refusal) = &state.refusal {
                dialog.colored_label(config.theme.conflict, refusal);
                dialog.add_space(6.0);
            }
            buttons(dialog, state, config, view.project, &mut actions);
            dialog.add_space(14.0);
            project_settings(dialog, state, config, view.project, &mut actions);
            tasks(dialog, config, &view, &mut actions);
        });
    // Escape и щелчок мимо окна закрывают его; начатый экспорт продолжается.
    if modal.should_close() {
        state.open = false;
    }
    actions
}

fn form(
    ui: &mut Ui,
    draft: &mut ExportDraft,
    config: &AppConfig,
    project: &Project,
    actions: &mut Vec<ExportUiAction>,
) {
    let caption = config.theme.text_secondary;
    ui.horizontal(|row| {
        row.colored_label(caption, "File");
        row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |right| {
            if secondary_button(right, "Choose…", config).clicked() {
                actions.push(ExportUiAction::ChooseFile {
                    suggested: PathBuf::from(draft.output.trim()),
                });
            }
            right.add(TextEdit::singleline(&mut draft.output).desired_width(f32::INFINITY));
        });
    });
    ui.horizontal(|row| {
        row.colored_label(caption, "Range (seconds)");
        row.add(TextEdit::singleline(&mut draft.start.text).desired_width(70.0));
        row.label("to");
        row.add(TextEdit::singleline(&mut draft.end.text).desired_width(70.0));
        let whole = format_seconds(project.content_duration());
        row.colored_label(caption, format!("of {whole}"));
    });
    ui.horizontal(|row| {
        row.colored_label(caption, "Frame size");
        row.add(TextEdit::singleline(&mut draft.width).desired_width(60.0));
        row.label("×");
        row.add(TextEdit::singleline(&mut draft.height).desired_width(60.0));
        row.colored_label(caption, "px");
        row.add_space(16.0);
        row.colored_label(caption, "FPS");
        row.add(TextEdit::singleline(&mut draft.fps_numerator).desired_width(55.0));
        row.label("/");
        row.add(TextEdit::singleline(&mut draft.fps_denominator).desired_width(45.0));
    });
    ui.horizontal(|row| {
        row.colored_label(caption, "Format");
        let mut format = draft.format;
        ComboBox::from_id_salt("export_format")
            .selected_text(format.label())
            .show_ui(row, |menu| {
                for choice in ExportFormat::ALL {
                    menu.selectable_value(&mut format, choice, choice.label());
                }
            });
        if format != draft.format {
            draft.set_format(format);
        }
        row.add_space(16.0);
        row.colored_label(caption, "Quality");
        ComboBox::from_id_salt("export_quality")
            .selected_text(draft.quality.label())
            .show_ui(row, |menu| {
                for choice in ExportQuality::ALL {
                    menu.selectable_value(&mut draft.quality, choice, choice.label());
                }
            });
        row.add_space(16.0);
        row.checkbox(&mut draft.include_audio, "Include audio");
    });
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
            if primary_button(right, "Export video", config).clicked() {
                match state.draft.request(project) {
                    Ok(request) => actions.push(ExportUiAction::Start(request)),
                    Err(refusal) => state.refusal = Some(refusal),
                }
            }
        });
    });
}

/// Секция document-owned project settings: применяется отдельным явным command intent.
fn project_settings(
    ui: &mut Ui,
    state: &mut ExportUiState,
    config: &AppConfig,
    project: &Project,
    actions: &mut Vec<ExportUiAction>,
) {
    let header = if state.show_project_settings {
        "Hide project settings"
    } else {
        "Project settings"
    };
    if secondary_button(ui, header, config).clicked() {
        state.show_project_settings = !state.show_project_settings;
    }
    if !state.show_project_settings {
        return;
    }
    ui.add_space(6.0);
    ui.colored_label(
        config.theme.text_secondary,
        "These values are stored in the project through Undo/Redo. Window layout is stored separately.",
    );
    ui.horizontal(|row| {
        row.colored_label(config.theme.text_secondary, "Audio");
        row.add(TextEdit::singleline(&mut state.draft.sample_rate).desired_width(72.0));
        row.label("Hz");
        row.add(TextEdit::singleline(&mut state.draft.channels).desired_width(36.0));
        row.label("channels");
        if primary_button(row, "Apply to project", config).clicked() {
            match state.draft.project_settings(project.settings()) {
                Ok(settings) => {
                    state.refusal = None;
                    actions.push(ExportUiAction::SetProjectSettings(settings));
                }
                Err(error) => state.refusal = Some(error),
            }
        }
    });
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
    ui.colored_label(config.theme.text_primary, "Background tasks");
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
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::same(6))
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
                row.add(ProgressBar::new(fraction).desired_width(row.available_width()));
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

fn dialog_frame(config: &AppConfig) -> Frame {
    Frame::new()
        .fill(config.theme.panel_bg)
        .stroke(Stroke::new(1.0, config.theme.border_control))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(16))
}

fn primary_button(ui: &mut Ui, label: &str, config: &AppConfig) -> egui::Response {
    let button = egui::Button::new(RichText::new(label).color(config.theme.on_accent))
        .fill(config.theme.accent)
        .stroke(Stroke::new(1.0, config.theme.accent_pressed));
    ui.add(button)
}

fn secondary_button(ui: &mut Ui, label: &str, config: &AppConfig) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).color(config.theme.text_primary))
            .fill(config.theme.surface_raised)
            .stroke(Stroke::new(1.0, config.theme.border_control)),
    )
}
