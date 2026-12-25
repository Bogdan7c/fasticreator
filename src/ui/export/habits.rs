//! Привычки проекта: что бывает с клипами само собой. В отличие от полей экспорта они действуют
//! сразу: иначе выключенный здесь смаз всё равно попал бы в файл.
use super::{ExportUiAction, ExportUiState, form};
use crate::config::AppConfig;
use crate::model::motion_blur::{MotionBlur, ShutterAngle};
use crate::model::settings::{KeepEnds, ProjectSettings};
use crate::widgets::chrome::toggle_switch_with;
use crate::widgets::control::{Availability, Selection};
use egui::{ComboBox, Ui};

const ANGLE_WIDTH: f32 = 42.0;

pub(super) fn show(
    ui: &mut Ui,
    state: &mut ExportUiState,
    config: &AppConfig,
    settings: ProjectSettings,
    actions: &mut Vec<ExportUiAction>,
) {
    let wanted = keep_ends(ui, config, settings);
    let wanted = motion_blur(ui, state, config, wanted);
    if wanted != settings {
        actions.push(ExportUiAction::SetProjectSettings(wanted));
    }
}

fn keep_ends(ui: &mut Ui, config: &AppConfig, settings: ProjectSettings) -> ProjectSettings {
    let mut chosen = settings.keep_ends();
    form::row(ui, "Keep ends", config, |row| {
        ComboBox::from_id_salt("keep-ends")
            .selected_text(chosen.label())
            .show_ui(row, |list| {
                for choice in KeepEnds::ALL {
                    list.selectable_value(&mut chosen, choice, choice.label());
                }
            });
        let about = "Entrance and exit keep their speed when trimmed";
        row.colored_label(config.theme.text_secondary, about);
    });
    settings.with_keep_ends(chosen)
}

fn motion_blur(
    ui: &mut Ui,
    state: &mut ExportUiState,
    config: &AppConfig,
    settings: ProjectSettings,
) -> ProjectSettings {
    const LABEL: &str = "Motion blur";
    let secondary = config.theme.text_secondary;
    let mut blur = settings.motion_blur();
    form::row(ui, LABEL, config, |row| {
        let switch = Selection::of(blur.enabled);
        if toggle_switch_with(row, switch, LABEL, Availability::enabled(), config).clicked() {
            blur.enabled = !blur.enabled;
        }
        if !settings.motion_blur().enabled {
            row.colored_label(secondary, "Moving clips stay sharp");
            return;
        }
        let typed = state.shutter.get_or_insert_with(|| shown(blur));
        let field = form::text_field(row, typed, ANGLE_WIDTH);
        if field.lost_focus()
            && let Ok(degrees) = typed.trim().parse::<u32>()
        {
            blur.angle = ShutterAngle::new(u16::try_from(degrees).unwrap_or(u16::MAX));
        }
        if !field.has_focus() {
            // Непонятное слово и угол за пределами сменяются тем, что действует на самом деле.
            state.shutter = None;
        }
        row.colored_label(
            secondary,
            "° shutter. 180° is the film look, more is stronger",
        );
    });
    settings.with_motion_blur(blur)
}

fn shown(blur: MotionBlur) -> String {
    blur.angle.degrees().to_string()
}
