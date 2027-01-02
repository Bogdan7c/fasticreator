//! Окно настроек проекта: размер кадра, частота, звук и привычки.
//!
//! Открывается из меню File и щелчком по размеру в нижней строке. Поля — черновик: проект меняется одной
//! правкой по кнопке Apply, и один Ctrl+Z возвращает всё как было.
use super::export::form;
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    model::{
        motion_blur::ShutterAngle,
        settings::{AudioSettings, FrameRate, FrameSize, KeepEnds, ProjectSettings, SettingsEdit},
    },
    theme::fonts,
    widgets::{
        button::{ButtonLook, labelled_button},
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        dialog::dialog,
    },
};
use egui::{Align, ComboBox, Id, Key, Layout, Ui, WidgetInfo, WidgetType};

const WIDTH: f32 = 470.0;
const SIDE_WIDTH: f32 = 56.0;
const RATE_WIDTH: f32 = 72.0;
const ANGLE_WIDTH: f32 = 42.0;
const SOUNDS: [(u16, &str); 2] = [(1, "Mono"), (2, "Stereo")];
/// Все готовые размеры видны сразу, без прокрутки.
const SIZE_LIST_HEIGHT: f32 = 280.0;
/// Употребительные размеры, чтобы не набирать их руками. Любой другой вписывается в поля.
const READY_SIZES: [(&str, u32, u32); 8] = [
    ("Full HD 16:9", 1920, 1080),
    ("4K 16:9", 3840, 2160),
    ("HD 16:9", 1280, 720),
    ("Vertical 9:16", 1080, 1920),
    ("Vertical 4K 9:16", 2160, 3840),
    ("Portrait 4:5", 1080, 1350),
    ("Square 1:1", 1080, 1080),
    ("Classic 4:3", 1440, 1080),
];

/// Состояние окна; в проект не записывается.
#[derive(Debug, Clone, Default)]
pub struct ProjectSettingsWindow {
    /// `None` — окно закрыто.
    draft: Option<Draft>,
}

/// Введённое. Числа хранятся текстом: недописанное число — нормальное состояние поля.
#[derive(Debug, Clone)]
struct Draft {
    /// Настройки, с которыми окно открыли: применится только то, что с тех пор поменяли в нём.
    opened: ProjectSettings,
    width: String,
    height: String,
    frame_rate: FrameRate,
    sample_rate: String,
    channels: u16,
    keep_ends: KeepEnds,
    blurs: bool,
    shutter: String,
    /// Почему введённое нельзя применить.
    refusal: Option<String>,
}

impl ProjectSettingsWindow {
    pub fn open(&mut self, settings: ProjectSettings) {
        self.draft = Some(Draft::of(settings));
    }

    pub const fn is_open(&self) -> bool {
        self.draft.is_some()
    }
}

impl Draft {
    fn of(settings: ProjectSettings) -> Self {
        let blur = settings.motion_blur();
        Self {
            opened: settings,
            width: settings.frame_size().width().to_string(),
            height: settings.frame_size().height().to_string(),
            frame_rate: settings.frame_rate(),
            sample_rate: settings.audio().sample_rate_hz().to_string(),
            channels: settings.audio().channels(),
            keep_ends: settings.keep_ends(),
            blurs: blur.enabled,
            shutter: blur.angle.degrees().to_string(),
            refusal: None,
        }
    }

    /// Что в окне поменяли.
    fn edits(&self) -> Result<Vec<SettingsEdit>, String> {
        let opened = self.opened;
        let size = FrameSize::new(
            whole_number("Frame width", &self.width)?,
            whole_number("Frame height", &self.height)?,
        )
        .map_err(|_| "Frame width and height must be greater than zero.".to_owned())?;
        let sample_rate = whole_number("Audio sample rate", &self.sample_rate)?;
        let audio = AudioSettings::new(sample_rate, self.channels)
            .map_err(|_| "Audio sample rate must be greater than zero.".to_owned())?;
        let mut blur = opened.motion_blur();
        blur.enabled = self.blurs;
        if self.blurs {
            let degrees = whole_number("Shutter angle", &self.shutter)?;
            // Слишком большой угол `ShutterAngle` сам приводит к своему пределу.
            blur.angle = ShutterAngle::new(u16::try_from(degrees).unwrap_or(u16::MAX));
        }
        let wanted = opened
            .with_frame_size(size)
            .with_frame_rate(self.frame_rate)
            .with_audio(audio.with_output_of(opened.audio()))
            .with_keep_ends(self.keep_ends)
            .with_motion_blur(blur);
        Ok(wanted.edits_since(opened))
    }
}

fn whole_number(label: &str, text: &str) -> Result<u32, String> {
    let number = text.trim().parse();
    number.map_err(|_| format!("{label} must be a whole number."))
}

/// Рисует окно и отдаёт правки, когда нажали Apply.
pub fn show(
    ui: &mut Ui,
    window: &mut ProjectSettingsWindow,
    config: &AppConfig,
) -> Option<Vec<SettingsEdit>> {
    let draft = window.draft.as_mut()?;
    let mut answer = None;
    let modal = dialog(Id::new("project_settings_window"), config).show(ui.ctx(), |body| {
        body.set_width(WIDTH);
        let theme = &config.theme;
        body.label(fonts::strong("Project settings", 16.0, theme.text_primary));
        body.add_space(10.0);
        picture(body, draft, config);
        sound(body, draft, config);
        keep_ends(body, draft, config);
        motion_blur(body, draft, config);
        body.add_space(12.0);
        if let Some(refusal) = &draft.refusal {
            body.colored_label(theme.conflict, refusal);
            body.add_space(6.0);
        }
        answer = buttons(body, config);
    });
    // Escape закрывает окно. Промах мышью мимо окна его не закрывает: пропало бы введённое.
    if modal.should_close() && !modal.backdrop_response.clicked() {
        answer = Some(Answer::Cancel);
    }
    match answer? {
        Answer::Cancel => window.draft = None,
        Answer::Apply => match draft.edits() {
            Ok(edits) => {
                window.draft = None;
                return Some(edits).filter(|edits| !edits.is_empty());
            }
            Err(refusal) => draft.refusal = Some(refusal),
        },
    }
    None
}

/// Enter в поле применяет всё окно, как и его главная кнопка.
const BY_ENTER: &[&str] = &["project.set"];

#[derive(Clone, Copy)]
enum Answer {
    Cancel,
    Apply,
}

fn buttons(ui: &mut Ui, config: &AppConfig) -> Option<Answer> {
    let mut answer = None;
    ui.with_layout(Layout::right_to_left(Align::Center), |row| {
        let mut button =
            |label, look| labelled_button(row, None, label, look, Availability::enabled(), config);
        let apply = button("Apply", ButtonLook::Accent);
        if apply.leads_to(&["project.set"]).clicked() {
            answer = Some(Answer::Apply);
        }
        if button("Cancel", ButtonLook::Raised).clicked() {
            answer = Some(Answer::Cancel);
        }
        if row.input(|input| input.key_pressed(Key::Enter)) {
            answer = Some(Answer::Apply);
        }
    });
    answer
}

/// Поле с числом. Вслух у каждого своё имя: в одной строке их бывает и два.
fn number_field(row: &mut Ui, name: &str, text: &mut String, width: f32) {
    let field = form::text_field(row, text, width).leads_to(BY_ENTER);
    field.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, name));
}

fn picture(ui: &mut Ui, draft: &mut Draft, config: &AppConfig) {
    let secondary = config.theme.text_secondary;
    form::row(ui, "Frame", config, |row| {
        number_field(row, "Frame width", &mut draft.width, SIDE_WIDTH);
        row.colored_label(secondary, "×");
        number_field(row, "Frame height", &mut draft.height, SIDE_WIDTH);
        row.colored_label(secondary, "px");
        let is_current = |(_, width, height): &&(&str, u32, u32)| {
            draft.width.trim() == width.to_string() && draft.height.trim() == height.to_string()
        };
        let current = READY_SIZES.iter().find(is_current);
        let current = current.map_or("Custom", |(label, ..)| label);
        ComboBox::from_id_salt("project_frame_size")
            .selected_text(current)
            .height(SIZE_LIST_HEIGHT)
            .show_ui(row, |menu| {
                for (label, width, height) in READY_SIZES {
                    let text = format!("{label}  ·  {width}×{height}");
                    if menu.selectable_label(label == current, text).clicked() {
                        draft.width = width.to_string();
                        draft.height = height.to_string();
                    }
                }
            });
    });
    form::row(ui, "Frame rate", config, |row| {
        form::frame_rate(row, "project_frame_rate", &mut draft.frame_rate);
        row.colored_label(secondary, "fps");
    });
}

fn sound(ui: &mut Ui, draft: &mut Draft, config: &AppConfig) {
    form::row(ui, "Audio", config, |row| {
        number_field(row, "Sample rate", &mut draft.sample_rate, RATE_WIDTH);
        row.colored_label(config.theme.text_secondary, "Hz");
        let current = SOUNDS.iter().find(|(count, _)| *count == draft.channels);
        ComboBox::from_id_salt("project_channels")
            .selected_text(current.map_or("Custom", |(_, label)| label))
            .show_ui(row, |menu| {
                for (count, label) in SOUNDS {
                    menu.selectable_value(&mut draft.channels, count, label);
                }
            });
    });
}

fn keep_ends(ui: &mut Ui, draft: &mut Draft, config: &AppConfig) {
    form::row(ui, "Keep ends", config, |row| {
        ComboBox::from_id_salt("keep-ends")
            .selected_text(draft.keep_ends.label())
            .show_ui(row, |list| {
                for choice in KeepEnds::ALL {
                    list.selectable_value(&mut draft.keep_ends, choice, choice.label());
                }
            });
        let about = "Entrance and exit keep their speed when trimmed";
        row.colored_label(config.theme.text_secondary, about);
    });
}

fn motion_blur(ui: &mut Ui, draft: &mut Draft, config: &AppConfig) {
    const LABEL: &str = "Motion blur";
    let secondary = config.theme.text_secondary;
    form::row(ui, LABEL, config, |row| {
        let switch = Selection::of(draft.blurs);
        if toggle_switch_with(row, switch, LABEL, Availability::enabled(), config).clicked() {
            draft.blurs = !draft.blurs;
        }
        if !draft.blurs {
            row.colored_label(secondary, "Moving clips stay sharp");
            return;
        }
        number_field(row, "Shutter angle", &mut draft.shutter, ANGLE_WIDTH);
        let about = "° shutter. 180° is the film look, more is stronger";
        row.colored_label(secondary, about);
    });
}
