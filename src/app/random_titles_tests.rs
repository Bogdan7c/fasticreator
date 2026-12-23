//! Случайные правки титров для случайного монтажа.
use super::{Dice, Window, seconds};
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        project::{ClipContent, Project},
        text::{
            CycleKind, FontChange, MoveOrder, MovePreset, TextColor, TextCycle, TextEdit,
            TextLayer, TextMotion, TextParameter, TextRange, TextUnit, ready_templates,
        },
    },
};

/// Буквы разной длины в байтах, склеенный знак и перенос строки.
const PIECES: [&str; 7] = ["а", "Zo", "é", "👨‍👩‍👧", "\n", " ", "слово "];
const LAYERS: [TextLayer; 5] = [
    TextLayer::Gradient,
    TextLayer::Outline,
    TextLayer::Shadow,
    TextLayer::Glow,
    TextLayer::Plate,
];

fn titles(document: &Project) -> Vec<(ClipId, String)> {
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    clips
        .filter_map(|clip| match clip.content() {
            ClipContent::Text { text } => Some((clip.id(), text.clone())),
            _ => None,
        })
        .collect()
}

/// Отрезок по границам букв; бывает пустым.
fn random_range(dice: &mut Dice, text: &str) -> TextRange {
    let mut edges: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    edges.push(text.len());
    let (one, other) = (dice.pick(&edges), dice.pick(&edges));
    one.min(other)..one.max(other)
}

fn random_motion(dice: &mut Dice) -> TextMotion {
    let movement = |dice: &mut Dice| {
        (dice.roll(3) > 0).then(|| {
            let mut movement = dice.pick(&MovePreset::ALL).movement();
            movement.unit = dice.pick(&TextUnit::ALL);
            movement.order = dice.pick(&MoveOrder::ALL);
            movement.duration = seconds(f64::from(dice.between(0.05, 6.0)));
            movement.overlap = dice.between(0.0, 100.0);
            movement
        })
    };
    TextMotion {
        entrance: movement(dice),
        exit: movement(dice),
        cycle: (dice.roll(2) == 0).then(|| TextCycle::new(dice.pick(&CycleKind::ALL))),
    }
}

/// Правит случайный титр монтажа, если он есть.
pub(super) fn edit_title(window: &mut Window, dice: &mut Dice) -> String {
    let titles = titles(window.app().document());
    if titles.is_empty() {
        window.app().create_title();
        window.settle();
        return "title".to_owned();
    }
    let (clip, text) = titles[dice.roll(titles.len())].clone();
    let range = random_range(dice, &text);
    let color = TextColor::rgba(dice.roll(256) as u8, 90, 200, dice.roll(256) as u8);
    let edit = match dice.roll(9) {
        0 | 1 => TextEdit::Replace {
            range,
            with: dice.pick(&PIECES).to_owned(),
        },
        2 => TextEdit::Write(PIECES[..dice.roll(PIECES.len())].concat()),
        3 => TextEdit::PartColor { range, color },
        4 => TextEdit::PartFont {
            range,
            change: FontChange::Weight(dice.pick(&[300, 700, 900])),
        },
        5 => TextEdit::Switch {
            layer: dice.pick(&LAYERS),
            on: dice.roll(3) > 0,
        },
        6 => TextEdit::Motion(Box::new(random_motion(dice))),
        7 => {
            let ready = ready_templates();
            TextEdit::Dress(Box::new(ready[dice.roll(ready.len())].clone()))
        }
        _ => {
            let key = EditorCommand::SetClipKeyframe {
                clip,
                parameter: KeyframeParameter::Text(dice.pick(&TextParameter::ALL)),
                at: seconds(f64::from(dice.between(0.0, 3.0))),
                value: dice.between(0.0, 200.0).into(),
            };
            return apply(window, key);
        }
    };
    apply(window, EditorCommand::EditClipText { clip, edit })
}

fn apply(window: &mut Window, command: EditorCommand) -> String {
    let told = format!("{command:?}");
    let action = EditorAction::Command(command);
    window.app().apply_actions(vec![action]);
    window.settle();
    told
}

/// Части титра, которые режут букву или вылезли за текст.
pub(super) fn broken_title(document: &Project) -> Option<String> {
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    clips.into_iter().find_map(|clip| {
        let (ClipContent::Text { text }, Some(title)) = (clip.content(), clip.text_presentation())
        else {
            return None;
        };
        let mut parts = title.parts().as_slice().iter().map(|part| &part.range);
        let broken = parts.find(|range| text.get((*range).clone()).is_none_or(str::is_empty))?;
        Some(format!("часть {broken:?} не помещается в «{text}»"))
    })
}
