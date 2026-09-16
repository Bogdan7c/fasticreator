//! Окно export simulation и единый список фоновых задач.
//!
//! Здесь нет знания о provider-ах или mutable document. Панель собирает проверенный intent,
//! показывает capabilities и возвращает действия владельцу приложения; запуск, snapshot и
//! обработка `MediaEvent` остаются в `export::ExportQueue`.

use eframe::egui::{
    Color32, ComboBox, CornerRadius, Frame, Id, Margin, Modal, ProgressBar, RichText, Stroke,
    TextEdit, Ui,
};

use crate::app::auto_caption::{AutoCaptionJobId, AutoCaptionPhase, AutoCaptionQueue};
use crate::config::AppConfig;
use crate::export::{
    ExportAudio, ExportCapabilities, ExportContainer, ExportJobId, ExportPhase, ExportQuality,
    ExportQueue, ExportRequest, ExportValidationError,
};
use crate::library::{ImportId, ImportQueue};
use crate::model::project::Project;
use crate::model::settings::{AudioSettings, FrameRate, FrameSize, ProjectSettings};
use crate::model::time::{Time, TimeRange};

/// Состояние диалога, которое относится только к текущему окну и не сериализуется в проект.
#[derive(Debug, Clone, Default)]
pub struct ExportUiState {
    open: bool,
    output_path: String,
    range_start_seconds: String,
    range_end_seconds: String,
    width: String,
    height: String,
    fps_numerator: String,
    fps_denominator: String,
    sample_rate: String,
    channels: String,
    profile: usize,
    quality: usize,
    include_audio: bool,
    show_project_settings: bool,
    validation_error: Option<String>,
}

impl ExportUiState {
    /// Открываем диалог и создаём новый draft из document settings, а не из констант UI.
    pub fn open(&mut self, project: &Project, capabilities: &ExportCapabilities) {
        let settings = project.settings();
        self.open = true;
        self.output_path = suggested_output_path(capabilities);
        self.range_start_seconds = "0".to_owned();
        self.range_end_seconds = format_seconds(project.content_duration());
        self.width = settings.frame_size().width().to_string();
        self.height = settings.frame_size().height().to_string();
        self.fps_numerator = settings.frame_rate().ratio().numerator().to_string();
        self.fps_denominator = settings.frame_rate().ratio().denominator().to_string();
        self.sample_rate = settings.audio().sample_rate_hz().to_string();
        self.channels = settings.audio().channels().to_string();
        self.profile = 0;
        self.quality = default_quality_index(capabilities, self.profile);
        self.include_audio = true;
        self.show_project_settings = false;
        self.validation_error = None;
    }

    /// Закрыт ли modal: app вызывает draw в каждом кадре, но фон не получает input при закрытии.
    pub const fn is_open(&self) -> bool {
        self.open
    }
}

/// Намерения окна export и его общего списка задач.
#[derive(Debug, Clone, PartialEq)]
pub enum ExportUiAction {
    /// Запустить только явно подписанную simulation.
    StartSimulation(ExportRequest),
    /// Повторить export с сохранённым снимком.
    RetryExport(ExportJobId),
    /// Попросить executor отменить export.
    CancelExport(ExportJobId),
    /// Повторить synthetic caption с уже captured playhead.
    RetryAutoCaption(AutoCaptionJobId),
    /// Попросить executor отменить synthetic caption.
    CancelAutoCaption(AutoCaptionJobId),
    /// Общий task list передал отмену уже существующему import flow.
    CancelImport(ImportId),
    /// Общий task list передал повтор уже существующему import flow.
    RetryImport(ImportId),
    /// Сменить document-owned project settings через command layer.
    SetProjectSettings(ProjectSettings),
}

/// Read-only данные modal одного кадра.
///
/// Группируем их по смыслу, чтобы вызов панели не зависел от порядка семи ссылок и не получил
/// mutable доступ к владельцам document или task lifecycle.
pub(crate) struct ExportUiView<'a> {
    project: &'a Project,
    capabilities: &'a ExportCapabilities,
    exports: &'a ExportQueue,
    captions: &'a AutoCaptionQueue,
    imports: &'a ImportQueue,
}

impl<'a> ExportUiView<'a> {
    /// Собираем read-only срез состояния; запуск и изменения остаются у `EditorApp`.
    pub(crate) const fn new(
        project: &'a Project,
        capabilities: &'a ExportCapabilities,
        exports: &'a ExportQueue,
        captions: &'a AutoCaptionQueue,
        imports: &'a ImportQueue,
    ) -> Self {
        Self {
            project,
            capabilities,
            exports,
            captions,
            imports,
        }
    }
}

/// Рисуем modal поверх всех панелей и возвращаем его действия.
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
            dialog.set_min_width(530.0);
            dialog.horizontal(|row| {
                row.colored_label(
                    config.theme.text_primary,
                    RichText::new("Export").size(16.0),
                );
                row.add_space(8.0);
                row.colored_label(
                    config.theme.text_secondary,
                    "Simulation only — no video file will be created.",
                );
            });
            dialog.add_space(8.0);
            production_status(dialog, config, view.capabilities);
            dialog.add_space(10.0);
            form(dialog, state, config, view.project, view.capabilities);
            dialog.add_space(10.0);
            if let Some(error) = &state.validation_error {
                dialog.colored_label(config.theme.conflict, error);
                dialog.add_space(6.0);
            }
            dialog.horizontal(|row| {
                if secondary_button(row, "Close", config).clicked() {
                    state.open = false;
                }
                row.with_layout(
                    eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
                    |right| {
                        let enabled = view.capabilities.simulation().is_supported();
                        let start = primary_button(right, "Run simulated export", enabled, config);
                        if start.clicked() {
                            match request_from_draft(
                                state,
                                view.capabilities,
                                view.project.content_duration(),
                            ) {
                                Ok(request) => {
                                    state.validation_error = None;
                                    actions.push(ExportUiAction::StartSimulation(request));
                                }
                                Err(error) => state.validation_error = Some(error),
                            }
                        }
                    },
                );
            });
            dialog.add_space(14.0);
            project_settings(dialog, state, config, view.project, &mut actions);
            dialog.add_space(14.0);
            dialog.separator();
            dialog.add_space(6.0);
            dialog.colored_label(config.theme.text_primary, "Background tasks");
            dialog.colored_label(
                config.theme.text_secondary,
                "Import analysis, auto captions and export share this task surface.",
            );
            dialog.add_space(6.0);
            show_import_tasks(dialog, config, view.imports, &mut actions);
            show_caption_tasks(dialog, config, view.captions, &mut actions);
            show_export_tasks(dialog, config, view.exports, &mut actions);
        });
    // Escape и click по backdrop закрывают верхний modal, не оставляя ввод под ним активным.
    if modal.should_close() {
        state.open = false;
    }
    actions
}

/// Форма export request. Значения остаются draft до нажатия simulation button.
fn form(
    ui: &mut Ui,
    state: &mut ExportUiState,
    config: &AppConfig,
    project: &Project,
    capabilities: &ExportCapabilities,
) {
    labeled_text(
        ui,
        "Output name or path",
        &mut state.output_path,
        "result.mp4",
        config,
    );
    ui.horizontal(|row| {
        row.colored_label(config.theme.text_secondary, "Range (seconds)");
        row.add(TextEdit::singleline(&mut state.range_start_seconds).desired_width(70.0));
        row.label("to");
        row.add(TextEdit::singleline(&mut state.range_end_seconds).desired_width(70.0));
        row.colored_label(
            config.theme.text_secondary,
            format!("of {}", format_seconds(project.content_duration())),
        );
    });
    ui.horizontal(|row| {
        row.colored_label(config.theme.text_secondary, "Frame size");
        row.add(TextEdit::singleline(&mut state.width).desired_width(60.0));
        row.label("×");
        row.add(TextEdit::singleline(&mut state.height).desired_width(60.0));
        row.colored_label(config.theme.text_secondary, "px");
        row.add_space(16.0);
        row.colored_label(config.theme.text_secondary, "FPS");
        row.add(TextEdit::singleline(&mut state.fps_numerator).desired_width(55.0));
        row.label("/");
        row.add(TextEdit::singleline(&mut state.fps_denominator).desired_width(45.0));
    });
    let profiles = capabilities.profiles();
    if profiles.is_empty() {
        ui.colored_label(
            config.theme.conflict,
            "The simulation provider did not declare an export profile.",
        );
        return;
    }
    state.profile = state.profile.min(profiles.len() - 1);
    let active_profile = &profiles[state.profile];
    ui.horizontal(|row| {
        row.colored_label(config.theme.text_secondary, "Container / codec");
        ComboBox::from_id_salt("export_profile")
            .selected_text(active_profile.format().label())
            .show_ui(row, |menu| {
                for (index, profile) in profiles.iter().enumerate() {
                    if menu
                        .selectable_value(&mut state.profile, index, profile.format().label())
                        .changed()
                    {
                        state.quality = default_quality_index(capabilities, state.profile);
                    }
                }
            });
        let profile = &profiles[state.profile];
        state.quality = state
            .quality
            .min(profile.qualities().len().saturating_sub(1));
        let quality = profile.qualities().get(state.quality).copied();
        row.colored_label(config.theme.text_secondary, "Quality");
        ComboBox::from_id_salt("export_quality")
            .selected_text(quality.map(ExportQuality::label).unwrap_or("Unavailable"))
            .show_ui(row, |menu| {
                for (index, choice) in profile.qualities().iter().copied().enumerate() {
                    menu.selectable_value(&mut state.quality, index, choice.label());
                }
            });
    });
    ui.horizontal(|row| {
        row.checkbox(&mut state.include_audio, "Include audio");
        row.colored_label(
            config.theme.text_secondary,
            "The mock confirms task flow, not an encoded audio stream.",
        );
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
        row.add(TextEdit::singleline(&mut state.sample_rate).desired_width(72.0));
        row.label("Hz");
        row.add(TextEdit::singleline(&mut state.channels).desired_width(36.0));
        row.label("channels");
        if primary_button(row, "Apply to project", true, config).clicked() {
            match project_settings_from_draft(state, project.settings()) {
                Ok(settings) => {
                    state.validation_error = None;
                    actions.push(ExportUiAction::SetProjectSettings(settings));
                }
                Err(error) => state.validation_error = Some(error),
            }
        }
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

/// Показываем jobs export с phase/progress/retry/cancel и без доступа к их снимкам.
fn show_export_tasks(
    ui: &mut Ui,
    config: &AppConfig,
    exports: &ExportQueue,
    actions: &mut Vec<ExportUiAction>,
) {
    for job in exports.jobs() {
        let request = job.snapshot().request();
        let detail = format!(
            "#{} · {} · {} · {} · {} · {} · revision {}",
            job.id().value(),
            request.output_path(),
            request.frame_size().label(),
            request.format().label(),
            request.quality().label(),
            request.audio().label(),
            job.snapshot().revision().value()
        );
        let progress = job
            .progress()
            .map(|(done, total)| (done as f32 / total.max(1) as f32).clamp(0.0, 1.0));
        let snapshot_format = job.snapshot().project().settings().label();
        task_row(
            ui,
            config,
            "Export simulation",
            &format!("{detail} · project {snapshot_format}"),
            export_phase(job.phase()),
            progress,
            |row| {
                if matches!(job.phase(), ExportPhase::Running)
                    && secondary_button(row, "Cancel", config).clicked()
                {
                    actions.push(ExportUiAction::CancelExport(job.id()));
                }
                if matches!(job.phase(), ExportPhase::Failed(_) | ExportPhase::Cancelled)
                    && secondary_button(row, "Retry", config).clicked()
                {
                    actions.push(ExportUiAction::RetryExport(job.id()));
                }
            },
        );
    }
}

/// Auto-caption использует тот же task-row, phase и progress semantics, что import/export.
fn show_caption_tasks(
    ui: &mut Ui,
    config: &AppConfig,
    captions: &AutoCaptionQueue,
    actions: &mut Vec<ExportUiAction>,
) {
    for job in captions.jobs() {
        let detail = format!(
            "#{} · captured at {} · revision {}",
            job.id().value(),
            format_seconds(job.snapshot().at()),
            job.snapshot().revision().value(),
        );
        let progress = job
            .progress()
            .map(|(done, total)| (done as f32 / total.max(1) as f32).clamp(0.0, 1.0));
        task_row(
            ui,
            config,
            "Auto captions (synthetic mock)",
            &detail,
            auto_caption_phase(job.phase()),
            progress,
            |row| {
                if matches!(job.phase(), AutoCaptionPhase::Running)
                    && secondary_button(row, "Cancel", config).clicked()
                {
                    actions.push(ExportUiAction::CancelAutoCaption(job.id()));
                }
                if matches!(
                    job.phase(),
                    AutoCaptionPhase::Failed(_) | AutoCaptionPhase::Cancelled
                ) && secondary_button(row, "Retry", config).clicked()
                {
                    actions.push(ExportUiAction::RetryAutoCaption(job.id()));
                }
            },
        );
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
                line.with_layout(
                    eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
                    actions,
                );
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

fn export_phase(phase: ExportPhase) -> &'static str {
    match phase {
        ExportPhase::Queued => "Queued",
        ExportPhase::Running => "Running",
        ExportPhase::Cancelling => "Cancelling — waiting for executor",
        ExportPhase::Succeeded => "Completed (simulation; no file created)",
        ExportPhase::Failed(_) => "Failed",
        ExportPhase::Cancelled => "Cancelled by executor",
    }
}

fn auto_caption_phase(phase: AutoCaptionPhase) -> &'static str {
    match phase {
        AutoCaptionPhase::Queued => "Queued",
        AutoCaptionPhase::Running => "Running",
        AutoCaptionPhase::Cancelling => "Cancelling — waiting for executor",
        AutoCaptionPhase::Succeeded => "Completed (synthetic text inserted)",
        AutoCaptionPhase::Failed(_) => "Failed",
        AutoCaptionPhase::Cancelled => "Cancelled by executor",
    }
}

fn production_status(ui: &mut Ui, config: &AppConfig, capabilities: &ExportCapabilities) {
    let text = if capabilities.production().is_supported() {
        "Production encoder capability is declared, but this build has no production route."
    } else {
        "Production export unavailable: no encoder backend is connected."
    };
    ui.horizontal(|row| {
        row.colored_label(config.theme.text_secondary, text);
        // Production button остаётся именно выключенной: даже future advertised capability не
        // создаёт ложный route, пока приложение не получит настоящий encoder adapter.
        primary_button(row, "Export video (production)", false, config)
            .on_disabled_hover_text("A production encoder backend is not connected in this build.");
    });
}

fn request_from_draft(
    state: &ExportUiState,
    capabilities: &ExportCapabilities,
    duration: Time,
) -> Result<ExportRequest, String> {
    let range = TimeRange::new(
        parse_seconds("Range start", &state.range_start_seconds)?,
        parse_seconds("Range end", &state.range_end_seconds)?,
    )
    .map_err(|_| "The export range must have a non-negative start before its end.".to_owned())?;
    let frame_size = FrameSize::new(
        parse_u32("Frame width", &state.width)?,
        parse_u32("Frame height", &state.height)?,
    )
    .map_err(|_| "Frame width and height must be greater than zero.".to_owned())?;
    let frame_rate = FrameRate::new(
        parse_u32("FPS numerator", &state.fps_numerator)?,
        parse_u32("FPS denominator", &state.fps_denominator)?,
    )
    .map_err(|_| "FPS must be a positive fraction.".to_owned())?;
    let profile = capabilities
        .profiles()
        .get(state.profile)
        .ok_or_else(|| "The provider no longer offers the selected export profile.".to_owned())?;
    let quality = profile
        .qualities()
        .get(state.quality)
        .copied()
        .ok_or_else(|| "The provider no longer offers the selected quality.".to_owned())?;
    let request = ExportRequest::new(
        state.output_path.clone(),
        range,
        frame_size,
        frame_rate,
        profile.format(),
        quality,
        if state.include_audio {
            ExportAudio::Include
        } else {
            ExportAudio::Muted
        },
    );
    request
        .validate(capabilities, duration)
        .map_err(validation_text)?;
    Ok(request)
}

fn project_settings_from_draft(
    state: &ExportUiState,
    existing: ProjectSettings,
) -> Result<ProjectSettings, String> {
    let frame_size = FrameSize::new(
        parse_u32("Project frame width", &state.width)?,
        parse_u32("Project frame height", &state.height)?,
    )
    .map_err(|_| "Project frame width and height must be greater than zero.".to_owned())?;
    let frame_rate = FrameRate::new(
        parse_u32("Project FPS numerator", &state.fps_numerator)?,
        parse_u32("Project FPS denominator", &state.fps_denominator)?,
    )
    .map_err(|_| "Project FPS must be a positive fraction.".to_owned())?;
    let channels = u16::try_from(parse_u32("Audio channels", &state.channels)?)
        .map_err(|_| "Audio channels must fit in an unsigned 16-bit value.".to_owned())?;
    let audio = AudioSettings::new(
        parse_u32("Audio sample rate", &state.sample_rate)?,
        channels,
    )
    .map_err(|_| "Audio sample rate and channel count must be greater than zero.".to_owned())?;
    Ok(ProjectSettings::new(frame_size, frame_rate, audio)
        .with_preview_quality(existing.preview_quality()))
}

fn parse_u32(label: &str, text: &str) -> Result<u32, String> {
    text.trim()
        .parse::<u32>()
        .map_err(|_| format!("{label} must be a whole number."))
}

fn parse_seconds(label: &str, text: &str) -> Result<Time, String> {
    let seconds = text
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("{label} must be a number of seconds."))?;
    Time::try_from_secs_f64(seconds)
        .map_err(|_| format!("{label} is outside the project time range."))
}

fn validation_text(error: ExportValidationError) -> String {
    match error {
        ExportValidationError::MissingOutputPath => {
            "Enter an output name or path before starting.".to_owned()
        }
        ExportValidationError::RangeOutsideDocument => {
            "The export range must stay inside the current sequence.".to_owned()
        }
        ExportValidationError::UnsupportedFormat => {
            "This container, codec and quality combination is not declared by the provider."
                .to_owned()
        }
    }
}

fn suggested_output_path(capabilities: &ExportCapabilities) -> String {
    let extension = capabilities
        .profiles()
        .first()
        .map(|profile| match profile.format().container() {
            ExportContainer::Mp4 => "mp4",
            ExportContainer::WebM => "webm",
        })
        .unwrap_or("mock");
    format!("untitled.{extension}")
}

fn default_quality_index(capabilities: &ExportCapabilities, profile: usize) -> usize {
    capabilities
        .profiles()
        .get(profile)
        .and_then(|profile| {
            profile
                .qualities()
                .iter()
                .position(|quality| *quality == ExportQuality::Standard)
        })
        .unwrap_or(0)
}

fn format_seconds(time: Time) -> String {
    format!("{:.3}", time.as_secs_f64())
}

fn labeled_text(ui: &mut Ui, label: &str, text: &mut String, hint: &str, config: &AppConfig) {
    ui.horizontal(|row| {
        row.colored_label(config.theme.text_secondary, label);
        row.add(
            TextEdit::singleline(text)
                .hint_text(hint)
                .desired_width(300.0),
        );
    });
}

fn dialog_frame(config: &AppConfig) -> Frame {
    Frame::new()
        .fill(config.theme.panel_bg)
        .stroke(Stroke::new(1.0, config.theme.border_control))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(16))
}

fn primary_button(
    ui: &mut Ui,
    label: &str,
    enabled: bool,
    config: &AppConfig,
) -> eframe::egui::Response {
    let button = eframe::egui::Button::new(RichText::new(label).color(config.theme.on_accent))
        .fill(config.theme.accent)
        .stroke(Stroke::new(1.0, config.theme.accent_pressed));
    ui.add_enabled(enabled, button)
}

fn secondary_button(ui: &mut Ui, label: &str, config: &AppConfig) -> eframe::egui::Response {
    ui.add(
        eframe::egui::Button::new(RichText::new(label).color(config.theme.text_primary))
            .fill(config.theme.surface_raised)
            .stroke(Stroke::new(1.0, config.theme.border_control)),
    )
}

#[cfg(test)]
mod tests {
    use crate::export::{ExportCapabilities, ExportCodec};
    use crate::model::fixtures::{Fixture, FixtureId};

    use super::*;

    #[test]
    fn draft_uses_provider_profiles_and_project_defaults() {
        let project = Fixture::load(FixtureId::FractionalFrameRate).into_project();
        let capabilities = ExportCapabilities::mock();
        let mut state = ExportUiState::default();
        state.open(&project, &capabilities);
        let request =
            request_from_draft(&state, &capabilities, project.content_duration()).unwrap();
        assert_eq!(request.frame_rate(), project.settings().frame_rate());
        assert_eq!(request.format().codec(), ExportCodec::H264);
        assert_eq!(request.quality(), ExportQuality::Standard);
    }

    #[test]
    fn invalid_form_is_rejected_before_task_start() {
        let project = Fixture::load(FixtureId::Demo).into_project();
        let capabilities = ExportCapabilities::mock();
        let mut state = ExportUiState::default();
        state.open(&project, &capabilities);
        state.range_end_seconds = "0".to_owned();
        assert!(request_from_draft(&state, &capabilities, project.content_duration()).is_err());
    }
}
