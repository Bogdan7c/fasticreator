//! Случайные правки семьи клипов: родители, группы, плашки по тексту и графика.
use super::super::editing_tests::{Window, seconds};
use super::Dice;
use crate::{
    editor::{CompoundEdit, EditorAction, EditorCommand, FamilyEdit},
    engine::{area_on_frame, frames_when_wrapped},
    model::{
        ids::ClipId,
        matte::{Matte, MatteReading},
        project::{Clip, LinkPolicy},
    },
};

/// Правит родство случайных клипов открытого монтажа. Отказ — тоже ответ: важно, что документ цел.
pub(super) fn edit_family(window: &mut Window, dice: &mut Dice) -> String {
    let document = window.app().document();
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
    let edit = match dice.roll(7) {
        0 => FamilyEdit::SetParent {
            clip: one,
            parent: (dice.roll(4) > 0).then_some(other),
            at,
        },
        1 => {
            let clips = vec![one, other];
            let middle = area_on_frame(document, &clips, at).map(|area| area.center);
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
            let Some(frames) = frames_when_wrapped(document, one, &titles, at) else {
                return format!("family: {one:?} is no plate");
            };
            FamilyEdit::Wrap {
                plate: one,
                titles,
                frames,
                at,
            }
        }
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
