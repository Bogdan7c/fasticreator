//! Случайные форматы кадра: завести, показать, переставить клипы в нём, вернуть их на место и убрать формат.
use super::super::editing_tests::Window;
use super::Dice;
use crate::{
    editor::EditorCommand,
    model::{
        frame_place::{Fit, PlacePart},
        ids::ClipId,
        pivot::PivotSpot,
        project::{Clip, FrameEdit, SafeZone, SequenceId},
        settings::FrameAspectPreset,
    },
};
use property::Id;

/// Отказ — тоже ответ.
pub(super) fn edit_formats(window: &mut Window, dice: &mut Dice) -> String {
    let Some(edit) = choose(window, dice) else {
        return format!("format: {:?}", window.app().document().viewpoint().format);
    };
    let told = format!("{edit:?}");
    window.app().apply_command(EditorCommand::Frames(edit));
    window.settle();
    told
}

fn choose(window: &mut Window, dice: &mut Dice) -> Option<FrameEdit> {
    let document = window.app().document();
    let formats: Vec<Id> = document
        .formats()
        .iter()
        .map(|format| format.id())
        .collect();
    if formats.is_empty() || formats.len() < 3 && dice.roll(5) == 0 {
        return Some(FrameEdit::Add {
            size: dice.pick(&FrameAspectPreset::ALL).frame_size(),
            name: String::new(),
        });
    }
    let format = dice.pick(&formats);
    let root = document.montage(SequenceId::Root)?;
    let clips: Vec<ClipId> = root.clips().map(Clip::id).collect();
    let clips: Vec<ClipId> = (0..2)
        .filter_map(|_| clips.get(dice.roll(clips.len().max(1))).copied())
        .collect();
    match dice.roll(9) {
        0 => Some(FrameEdit::Remove(format)),
        1 => {
            let edge = |dice: &mut Dice| dice.between(0.0, 0.4);
            let zone = SafeZone {
                name: "App".to_owned(),
                left: edge(dice),
                top: edge(dice),
                right: edge(dice),
                bottom: edge(dice),
            };
            Some(FrameEdit::SetZone {
                format: (dice.roll(3) > 0).then_some(format),
                zone: (dice.roll(3) > 0).then_some(zone),
            })
        }
        2 => Some(FrameEdit::Fit {
            format,
            clips,
            fit: match dice.roll(4) {
                0 => Fit::Auto,
                1 => Fit::Fill,
                2 => Fit::Whole,
                _ => Fit::Hold(dice.pick(&PivotSpot::ALL)),
            },
        }),
        3 => Some(FrameEdit::Forget {
            format,
            clips,
            parts: vec![dice.pick(&PlacePart::ALL)],
        }),
        // Дальше случайные правки идут в показанном формате.
        _ => {
            let shown = (dice.roll(4) > 0).then_some(format);
            window.app().wear_format(shown);
            None
        }
    }
}
