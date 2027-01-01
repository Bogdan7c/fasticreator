//! Что у клипа своё в открытом виде графики: точка у ручки и строка, которая возвращает всё как в первом.
use super::{outside, selection_view::InspectorSelection};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    editor::{CompoundEdit, EditorCommand},
    model::{
        frame_place::PlacePart,
        keyframe::{KeyframeParameter, StyleParameter},
        project::{Clip, FrameEdit, FrameFormat, Look, LookEdit, Project, SequenceId},
    },
};
use egui::{Label, Link, Rect, RichText, Sense, Ui, Vec2};

/// Место, где точку легко поймать указателем.
const DOT_AREA: f32 = 12.0;

/// Клип первого вида под выделенным. `None` — открыт первый вид, или выделено несколько клипов.
pub(super) fn beneath<'a>(selection: &'a InspectorSelection<'_>) -> Option<&'a Clip> {
    selection.document().worn_look()?;
    placed_beneath(selection)
}

/// Клип, от которого отсчитывают ручку `parameter`: в виде графики — первый вид, в другом формате кадра —
/// место, посчитанное редактором. Остальное у форматов общее, и отсчитывать его там не от чего.
pub(super) fn beneath_knob<'a>(
    selection: &'a InspectorSelection<'_>,
    parameter: StyleParameter,
) -> Option<&'a Clip> {
    let is_place = PlacePart::of(parameter).is_some();
    let has_own = is_place || selection.document().worn_look().is_some();
    placed_beneath(selection).filter(|_| has_own)
}

fn placed_beneath<'a>(selection: &'a InspectorSelection<'_>) -> Option<&'a Clip> {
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
    let (Some(clip), Some(base)) = (selection.single_clip(), placed_beneath(selection)) else {
        return;
    };
    // Место перед названием занимает цепочка связи.
    if clip.has_same_knob(base, parameter) || clip.lead(parameter).is_some() {
        return;
    }
    let middle = slot.center().y;
    outside::dot(ui, config, middle);
    if let Some(name) = shown_name(document) {
        let area = Rect::from_center_size(outside::dot_center(ui, middle), Vec2::splat(DOT_AREA));
        let id = ui.make_persistent_id(("own-look", parameter));
        ui.interact(area, id, Sense::hover())
            .on_hover_text(format!("Only in “{name}”"));
    }
}

/// Вид или формат, который сейчас на экране.
fn shown_name(document: &Project) -> Option<&str> {
    let look = document.worn_look().map(Look::name);
    look.or_else(|| document.worn_format().map(FrameFormat::name))
}

/// У правого края строки с именем: клип в этом виде другой, и всё своё можно снять. Место закреплено, и
/// ручки от появления надписи не сдвигаются.
pub(super) fn summary(
    line: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
) -> Option<EditorCommand> {
    let document = selection.document();
    let name = shown_name(document)?;
    let format = document.worn_format().map(FrameFormat::id);
    let is_own = |clip: &&Clip| match format {
        Some(format) => clip.frames().own(format).is_some(),
        None => {
            let base = document.clip_beneath(clip.id());
            base.is_some_and(|base| !clip.looks_like(base))
        }
    };
    let clips: Vec<_> = selection.clips().filter(is_own).map(Clip::id).collect();
    if clips.is_empty() {
        return None;
    }
    let reset = line
        .add_enabled(selection.is_editable(), Link::new("Reset"))
        .on_hover_text(if format.is_some() {
            "Let the editor place it again"
        } else {
            "Take everything from the first look again"
        });
    let note = format!("Different in “{name}”");
    let note = RichText::new(note).color(config.theme.text_secondary);
    line.add(Label::new(note).truncate());
    let edit = match (format, document.open_sequence(), document.worn_look()) {
        (Some(format), ..) => EditorCommand::Frames(FrameEdit::Forget {
            format,
            clips,
            parts: Vec::new(),
        }),
        (None, SequenceId::Compound(compound), Some(look)) => {
            let look = look.id();
            let edit = LookEdit::Forget { look, clips };
            EditorCommand::Compound(CompoundEdit::Look { compound, edit })
        }
        _ => return None,
    };
    reset
        .leads_to(&["look.forget", "format.forget"])
        .clicked()
        .then_some(edit)
}
