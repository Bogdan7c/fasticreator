//! Случайные правки семьи клипов: родители, группы, плашки по тексту и графика.
use super::super::editing_tests::{Window, seconds};
use super::Dice;
use crate::{
    editor::{CompoundEdit, CopiesEdit, EditorAction, EditorCommand, FamilyEdit, PinEdit},
    engine::{area_on_frame, frames_when_wrapped},
    model::{
        beside::{Beside, Side},
        copies::{Copies, CopiesKnob, ZoneKnob},
        ids::ClipId,
        keyframe::KeyframeParameter,
        mask::MaskVector,
        matte::{Matte, MatteReading},
        pins::PinKnob,
        project::{Clip, EndLengths, LineUp, LinkPolicy},
        time::Time,
    },
};

/// Правит родство случайных клипов открытого монтажа. Отказ — тоже ответ: важно, что документ цел.
pub(super) fn edit_family(window: &mut Window, dice: &mut Dice) -> String {
    let document = &window.app().controller.known();
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    let placed: Vec<&Clip> = clips.filter(|clip| clip.has_place()).collect();
    if placed.is_empty() {
        return "family: nobody".to_owned();
    }
    let any = |dice: &mut Dice| placed[dice.roll(placed.len())].id();
    let (one, other) = (any(dice), any(dice));
    let at = seconds(f64::from(dice.between(0.0, 8.0)));
    let groups: Vec<ClipId> = placed
        .iter()
        .filter(|clip| clip.is_group())
        .map(|clip| clip.id())
        .collect();
    let group = groups.first().copied().unwrap_or(one);
    let edit = match dice.roll(11) {
        8 => {
            let Some(beside) = document.beside_now(one, other, at, document.knowledge()) else {
                return "family: nothing to stand beside".to_owned();
            };
            let beside = Beside {
                side: dice.pick(&Side::ALL),
                gap: dice.between(-20.0, 90.0),
                ..beside
            };
            FamilyEdit::StandBeside {
                clip: one,
                beside: (dice.roll(4) > 0).then_some(beside),
                at,
            }
        }
        9 => FamilyEdit::LineUp {
            clips: vec![one, other, any(dice)],
            way: dice.pick(&[LineUp::Row, LineUp::Column]),
            at,
        },
        10 => {
            let compounds: Vec<_> = document.compounds().iter().map(|it| it.id()).collect();
            let Some(compound) = compounds.get(dice.roll(compounds.len().max(1))) else {
                return "family: no graphics".to_owned();
            };
            let ends = EndLengths {
                entrance: seconds(f64::from(dice.between(0.0, 3.0))),
                exit: seconds(f64::from(dice.between(0.0, 3.0))),
            };
            let edit = CompoundEdit::SetEnds {
                compound: *compound,
                ends: (dice.roll(3) > 0).then_some(ends),
            };
            return apply(window, EditorCommand::Compound(edit));
        }
        0 => FamilyEdit::SetParent {
            clip: one,
            parent: (dice.roll(4) > 0).then_some(other),
            at,
        },
        1 => {
            let clips = vec![one, other];
            let middle =
                area_on_frame(document, &clips, at, document.knowledge()).map(|area| area.center);
            FamilyEdit::Group {
                clips,
                middle: middle.unwrap_or_default(),
                at,
            }
        }
        2 => FamilyEdit::Ungroup { group, at },
        3 => FamilyEdit::Fold {
            group,
            folded: dice.roll(2) == 0,
        },
        4 => {
            let titles: Vec<ClipId> = document
                .titles_for(one)
                .iter()
                .map(|title| title.id())
                .filter(|_| dice.roll(2) == 0)
                .collect();
            let Some(frames) =
                frames_when_wrapped(document, one, &titles, at, document.knowledge())
            else {
                return format!("family: {one:?} is no plate");
            };
            FamilyEdit::Wrap {
                plate: one,
                titles,
                frames,
                at,
            }
        }
        6 if dice.roll(2) == 0 => return edit_copies(window, dice, one, at),
        6 => return edit_pins(window, dice, one, at),
        5 => {
            let mut matte = Matte::new(other, MatteReading::Brightness);
            matte.is_inverted = dice.roll(2) == 0;
            matte.shows_source = dice.roll(3) == 0;
            FamilyEdit::SetMatte {
                clip: one,
                matte: (dice.roll(4) > 0).then_some(matte),
            }
        }
        _ => {
            let fold = CompoundEdit::Fold {
                clips: vec![one, other],
                links: LinkPolicy::PreserveLinks,
                center: None,
            };
            return apply(window, EditorCommand::Compound(fold));
        }
    };
    apply(window, EditorCommand::Family(edit))
}

fn apply(window: &mut Window, command: EditorCommand) -> String {
    let told = format!("{command:?}");
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    told
}

/// Повторяет клип, крутит ручки копий, ставит им ключи и снова оставляет один клип.
fn edit_copies(window: &mut Window, dice: &mut Dice, clip: ClipId, at: Time) -> String {
    let known = window.app().document().clip(clip).and_then(Clip::copies);
    let place = MaskVector::new(dice.between(-400.0, 400.0), dice.between(-300.0, 300.0));
    let edit = match (dice.roll(8), known) {
        (0, Some(_)) => CopiesEdit::Remove,
        (6, Some(_)) => CopiesEdit::AddZone {
            place,
            radius: dice.between(0.0, 500.0),
        },
        (7, Some(copies)) => {
            let zones: Vec<_> = copies.zones().collect();
            let Some(zone) = zones.get(dice.roll(zones.len().max(1))).copied() else {
                return "copies: no zones".to_owned();
            };
            if dice.roll(3) == 0 {
                CopiesEdit::RemoveZone(zone)
            } else {
                let value = place.into();
                let parameter = KeyframeParameter::Copies(ZoneKnob::Place.id(zone));
                let command = EditorCommand::SetClipKeyframe {
                    clip,
                    parameter,
                    at,
                    value,
                };
                return apply(window, command);
            }
        }
        (5, Some(_)) => {
            let shapes = window.app().document().guides_for(clip);
            let shapes: Vec<ClipId> = shapes.iter().map(|shape| shape.id()).collect();
            let Some(shape) = shapes.get(dice.roll(shapes.len().max(1))) else {
                return "copies: no shape to follow".to_owned();
            };
            let way = dice.pick(&["path", "fill", "grid"]);
            let arrange = property::KnobValue::Choice(property::Id::new(way).unwrap());
            let values = [(CopiesKnob::Arrange.id(), arrange)];
            let edit = CopiesEdit::Values(values.into());
            apply(window, EditorCommand::EditCopies { clip, edit });
            CopiesEdit::Guide(*shape)
        }
        (1 | 2, Some(_)) => {
            let knob = dice.pick(&[
                CopiesKnob::Columns,
                CopiesKnob::EachTurn,
                CopiesKnob::NextSize,
                CopiesKnob::RandomSize,
            ]);
            let value = dice.between(1.0, 40.0);
            CopiesEdit::Values([(knob.id(), value.into())].into())
        }
        (3, Some(_)) => {
            let parameter = KeyframeParameter::Copies(CopiesKnob::NextTurn.id());
            return apply(
                window,
                EditorCommand::SetClipKeyframe {
                    clip,
                    parameter,
                    at,
                    value: dice.between(-30.0, 30.0).into(),
                },
            );
        }
        _ => {
            let picture = MaskVector::new(dice.between(20.0, 900.0), dice.between(20.0, 500.0));
            let fresh = Copies::fitting(picture, MaskVector::new(1920.0, 1080.0));
            CopiesEdit::Add(Box::new(fresh))
        }
    };
    apply(window, EditorCommand::EditCopies { clip, edit })
}

/// Прикалывает, тянет, крутит и вынимает булавки.
fn edit_pins(window: &mut Window, dice: &mut Dice, clip: ClipId, at: Time) -> String {
    let known = window.app().document().clip(clip).and_then(Clip::pins);
    let pins: Vec<_> = known.map_or_else(Vec::new, |pins| pins.numbers().collect());
    let place = MaskVector::new(dice.between(-400.0, 400.0), dice.between(-300.0, 300.0));
    let edit = match (dice.roll(5), pins.first()) {
        (0, Some(pin)) => PinEdit::Remove(*pin),
        (1, Some(pin)) => {
            PinEdit::Values([(PinKnob::Turn(*pin).id(), dice.between(-90.0, 90.0).into())].into())
        }
        (2, Some(pin)) => {
            let parameter = KeyframeParameter::Pin(PinKnob::Shift(*pin).id());
            return apply(
                window,
                EditorCommand::SetClipKeyframe {
                    clip,
                    parameter,
                    at,
                    value: place.into(),
                },
            );
        }
        (3, _) if dice.roll(4) == 0 => PinEdit::Clear,
        _ => PinEdit::Add { place, at },
    };
    apply(window, EditorCommand::EditPins { clip, edit })
}
