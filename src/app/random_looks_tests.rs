//! Случайные виды графики: завести, назвать, показать, вернуть клип к первому и убрать.
use super::super::editing_tests::Window;
use super::Dice;
use crate::{
    editor::{CompoundEdit, EditorCommand},
    model::{
        clip_style::StyleEdit,
        ids::ClipId,
        keyframe::StyleParameter,
        project::{Clip, LookEdit, Place, Project, SequenceId},
    },
};
use property::Id;

/// Отказ — тоже ответ.
pub(super) fn edit_looks(window: &mut Window, dice: &mut Dice) -> String {
    let compounds = window.app().document().compounds();
    let ids: Vec<_> = compounds.iter().map(|compound| compound.id()).collect();
    if ids.is_empty() {
        return "no graphics to dress".to_owned();
    }
    let compound = dice.pick(&ids);
    let sequence = SequenceId::Compound(compound);
    let graphic = window.app().document().compound(compound).unwrap();
    let looks: Vec<Id> = graphic.looks().iter().map(|look| look.id()).collect();
    if looks.is_empty() || looks.len() < 4 && dice.roll(5) == 0 {
        let like = (!looks.is_empty()).then(|| dice.pick(&looks));
        let edit = LookEdit::Add { like };
        return change(window, CompoundEdit::Look { compound, edit });
    }
    let look = dice.pick(&looks);
    let montage = window.app().document().montage(sequence).unwrap();
    let clips: Vec<ClipId> = montage.clips().map(Clip::id).collect();
    match dice.roll(9) {
        0 => {
            let edit = LookEdit::Remove(look);
            change(window, CompoundEdit::Look { compound, edit })
        }
        1 => {
            let name = format!("Look {}", dice.roll(9));
            let edit = LookEdit::Rename { look, name };
            change(window, CompoundEdit::Look { compound, edit })
        }
        2 if !clips.is_empty() => {
            let clips = vec![dice.pick(&clips)];
            let edit = LookEdit::Forget { look, clips };
            change(window, CompoundEdit::Look { compound, edit })
        }
        // Правка в виде, который сейчас не показан: так её сделал бы соседний клиент.
        3 | 4 if !clips.is_empty() => {
            let clip = dice.pick(&clips);
            let turn = f64::from(dice.between(-90.0, 90.0));
            let edits = vec![StyleEdit::Number(StyleParameter::Rotation, turn)];
            let place = Place {
                look: Some(look),
                ..Place::of(sequence)
            };
            let command = EditorCommand::EditClipStyle { clip, edits };
            let seat = window.app().controller.seat().at(place);
            window.app().carry_out_at(seat, command);
            window.settle();
            format!("turned {clip:?} in {place:?}")
        }
        // Дальше случайные правки идут в показанном виде.
        _ => {
            window.app().open_sequence(sequence);
            window.app().wear_look(Some(look));
            window.settle();
            format!("wear {look:?} of {compound:?}")
        }
    }
}

fn change(window: &mut Window, edit: CompoundEdit) -> String {
    let told = format!("{edit:?}");
    window.app().apply_command(EditorCommand::Compound(edit));
    window.settle();
    told
}

/// Вид отличается от основы только видом клипов: состав и время у них общие.
pub(super) fn broken_look(document: &Project) -> Option<String> {
    document.compounds().iter().find_map(|graphic| {
        let montage = document.montage(SequenceId::Compound(graphic.id()))?;
        let looks = graphic.looks().iter();
        let own = looks.flat_map(|look| look.clips().map(move |clip| (look, clip)));
        own.into_iter().find_map(|(look, clip)| {
            let base = montage.clips().find(|base| base.id() == clip.id());
            let is_sound = base.is_some_and(|base| {
                base.timeline() == clip.timeline() && base.source_start() == clip.source_start()
            });
            (!is_sound).then(|| {
                let base = base.map(Clip::timeline);
                format!(
                    "{:?} отстал от основы: {:?} и {base:?}",
                    look.id(),
                    clip.timeline()
                )
            })
        })
    })
}
