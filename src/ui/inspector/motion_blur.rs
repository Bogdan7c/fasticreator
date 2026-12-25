//! Смаз движения в разделе Transform. Строка появляется вместе с движением: у стоящего клипа
//! смазывать нечего.
use super::rows::{
    Edits, Home, NumberRowSpec, TypedRange, combo_row, key_slot, number_row, reset_beside,
};
use super::selection_view::InspectorSelection;
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::model::motion_blur::{ClipBlur, ShutterAngle};
use crate::model::project::Clip;
use crate::widgets::chrome::SliderScale;
use crate::widgets::control::Availability;
use crate::widgets::menu::menu_marked_row;
use egui::Ui;

const LABEL: &str = "Motion blur";

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    // Движение группы смазывает её клипы, у каждого из которых свой затвор.
    let moving = |clip: &Clip| {
        !clip.is_group() && clip.moves_on_screen() || clip.blur() != ClipBlur::default()
    };
    if !selection.clips().any(moving) {
        return;
    }
    let project = selection.project_blur();
    let as_project = if project.enabled {
        format!("As in project ({}°)", project.angle.degrees())
    } else {
        "As in project (off)".to_owned()
    };
    let current = selection.clip_value(Clip::blur);
    let shown = match current.single() {
        None => "Mixed",
        Some(ClipBlur::ByProject) => &as_project,
        Some(ClipBlur::Off) => "Off",
        Some(ClipBlur::Own(_)) => "Own shutter",
    };
    let set = |blur| EditorCommand::SetClipsBlur {
        clips: selection.clip_ids(),
        blur,
    };
    let own = match current.single() {
        Some(ClipBlur::Own(angle)) => *angle,
        _ => project.angle,
    };
    let row = combo_row(ui, config, LABEL, shown, availability, |menu| {
        for (label, blur) in [
            (as_project.as_str(), ClipBlur::ByProject),
            ("Off", ClipBlur::Off),
            ("Own shutter", ClipBlur::Own(own)),
        ] {
            let is_current = current.single() == Some(&blur);
            if menu_marked_row(menu, label, is_current, config).clicked() && !is_current {
                edits.commands.push(set(blur));
            }
        }
    });
    let slot = key_slot(row.right(), row.center().y);
    if current.single() != Some(&ClipBlur::default())
        && reset_beside(ui, config, slot, LABEL, availability)
    {
        edits.commands.push(set(ClipBlur::default()));
    }
    if !matches!(current.single(), Some(ClipBlur::Own(_))) {
        return;
    }
    let angle = selection.clip_value(|clip| match clip.blur() {
        ClipBlur::Own(angle) => f32::from(angle.degrees()),
        ClipBlur::ByProject | ClipBlur::Off => 0.0,
    });
    let spec = NumberRowSpec {
        label: "Shutter",
        id_salt: "clip-shutter",
        range: 1.0..=f32::from(ShutterAngle::TURN),
        typed: TypedRange::Wider(1.0..=f32::from(*ShutterAngle::LIMITS.end())),
        suffix: "°",
        decimals: 0,
        step: 1.0,
        scale: SliderScale::Linear,
        home: Home::At(f32::from(project.angle.degrees())),
    };
    let row = number_row(ui, config, spec, angle, availability, &mut edits.drag);
    if let Some(degrees) = row.value {
        let angle = ShutterAngle::new(degrees.round() as u16);
        edits.commands.push(set(ClipBlur::Own(angle)));
    }
}
