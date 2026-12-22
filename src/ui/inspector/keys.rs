//! Ромбик ключевого кадра рядом со своим свойством: ставит ключ на курсоре или убирает его.

use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::model::keyframe::KeyframeParameter;
use crate::model::time::Time;
use crate::widgets::chrome::report_button_accessibility;
use crate::widgets::control::Availability;
use crate::widgets::diamond::{DiamondFill, paint_diamond};
use egui::{Rect, Sense, Ui};

/// Что ромбик сделает по щелчку.
enum KeyEdit {
    Add,
    Remove,
}

/// Рисует ромбик в конце строки свойства. Состояния три: контур — ключей нет, белый — ключи
/// есть в других местах, бирюзовый — ключ стоит на курсоре.
pub(super) fn keyframe_button(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    parameter: KeyframeParameter,
    slot: Rect,
    availability: Availability,
    commands: &mut Vec<EditorCommand>,
) {
    // У нескольких клипов разные шкалы времени, поэтому общего ключа у них нет.
    let Some(clip) = selection.single_clip() else {
        return;
    };
    let playhead = selection.playhead();
    let availability = if clip.timeline().contains(playhead) {
        availability
    } else {
        Availability::disabled("Move the playhead inside this clip to edit keyframes.")
    };
    let at = Time::from_ticks(playhead.ticks().saturating_sub(clip.start().ticks()));
    let track = clip.keyframes().track(parameter);
    let edit = match track.key_at(at) {
        Some(_) => KeyEdit::Remove,
        None => KeyEdit::Add,
    };
    let (color, fill) = match edit {
        KeyEdit::Remove => (config.theme.accent, DiamondFill::Solid),
        KeyEdit::Add if track.is_animated() => (config.theme.text_primary, DiamondFill::Solid),
        KeyEdit::Add => (config.theme.text_secondary, DiamondFill::Outline),
    };
    let hint = match edit {
        KeyEdit::Add => format!("Add {} keyframe at the playhead", parameter.label()),
        KeyEdit::Remove => format!("Remove {} keyframe at the playhead", parameter.label()),
    };
    let id = ui.make_persistent_id(("keyframe-button", parameter.label()));
    let sense = if availability.is_enabled() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(slot, id, sense);
    let color = if availability.is_enabled() {
        color
    } else {
        color.gamma_multiply(DISABLED_OPACITY)
    };
    paint_diamond(ui.painter(), slot.center(), color, fill);
    report_button_accessibility(&response, availability, &hint);
    let hint = availability.reason().map_or(hint, str::to_owned);
    if response.on_hover_text(hint).clicked() {
        commands.push(match edit {
            KeyEdit::Remove => EditorCommand::DeleteClipKeyframe {
                clip: clip.id(),
                parameter,
                at,
            },
            KeyEdit::Add => EditorCommand::SetClipKeyframe {
                clip: clip.id(),
                parameter,
                at,
                value: parameter.read(&clip.evaluated_style_at(playhead)),
            },
        });
    }
}

/// Насколько бледнее недоступный ромбик.
const DISABLED_OPACITY: f32 = 0.4;
