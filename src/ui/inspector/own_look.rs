//! Что у клипа своё в открытом виде графики: точка у ручки и строка, которая возвращает всё как в первом.
use super::{outside, rows::Edits, selection_view::InspectorSelection};
use crate::{
    config::AppConfig,
    editor::{CompoundEdit, EditorCommand},
    model::{
        keyframe::KeyframeParameter,
        project::{Clip, LookEdit, SequenceId},
    },
    widgets::control::Availability,
};
use egui::{Link, Rect, Sense, Ui, Vec2};

/// Место, где точку легко поймать указателем.
const DOT_AREA: f32 = 12.0;

/// Клип первого вида под выделенным. `None` — открыт первый вид, или выделено несколько клипов.
pub(super) fn beneath<'a>(selection: &'a InspectorSelection<'_>) -> Option<&'a Clip> {
    let clip = selection.single_clip()?;
    selection.document().clip_beneath(clip.id())
}

/// Ставит точку у ручки, которая в этом виде своя.
pub(super) fn mark(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    parameter: KeyframeParameter,
    slot: Rect,
) {
    let document = selection.document();
    let (Some(clip), Some(base)) = (selection.single_clip(), beneath(selection)) else {
        return;
    };
    // Место перед названием занимает цепочка связи.
    if clip.has_same_knob(base, parameter) || clip.lead(parameter).is_some() {
        return;
    }
    let middle = slot.center().y;
    outside::dot(ui, config, middle);
    if let Some(look) = document.worn_look() {
        let area = Rect::from_center_size(outside::dot_center(ui, middle), Vec2::splat(DOT_AREA));
        let id = ui.make_persistent_id(("own-look", parameter));
        ui.interact(area, id, Sense::hover())
            .on_hover_text(format!("Only in “{}”", look.name()));
    }
}

/// Строка под именем клипа: он в этом виде другой, и всё своё можно снять.
pub(super) fn summary(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    let document = selection.document();
    let SequenceId::Compound(compound) = document.open_sequence() else {
        return;
    };
    let Some(look) = document.worn_look() else {
        return;
    };
    let is_own = |clip: &&Clip| {
        let base = document.clip_beneath(clip.id());
        base.is_some_and(|base| !clip.looks_like(base))
    };
    let clips: Vec<_> = selection.clips().filter(is_own).map(Clip::id).collect();
    if clips.is_empty() {
        return;
    }
    ui.horizontal(|line| {
        let note = format!("Different in “{}”", look.name());
        line.colored_label(config.theme.text_secondary, note);
        let reset = line.add_enabled(availability.is_enabled(), Link::new("Reset"));
        if reset
            .on_hover_text("Take everything from the first look again")
            .clicked()
        {
            let edit = LookEdit::Forget {
                look: look.id(),
                clips,
            };
            let edit = CompoundEdit::Look { compound, edit };
            edits.commands.push(EditorCommand::Compound(edit));
        }
    });
}
