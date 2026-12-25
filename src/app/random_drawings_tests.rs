//! Случайная жизнь рисунков из файлов: ввоз, новые версии файла, цвета и их ключи.
use super::super::editing_tests::{Window, seconds};
use super::Dice;
use crate::{
    drawings::{ReadDrawing, fonts_with},
    editor::{CompoundEdit, EditorAction, EditorCommand},
    model::{
        ids::CompoundId,
        keyframe::KeyframeParameter,
        project::{Clip, Material, SourceEdit},
    },
};
use property::{Id, KnobValue};
use std::path::Path;

/// Версия файла: каждая деталь может пропасть, сменить цвет или место.
fn read(dice: &mut Dice) -> ReadDrawing {
    let shades = ["#ff7a3d", "#ffffff", "#38bdf8"];
    let mut parts = String::from(r##"<rect id="Base" width="200" height="8" fill="#ff7a3d"/>"##);
    for name in ["Sun", "Hill", "Name"] {
        if dice.roll(4) > 0 {
            let (shade, x) = (dice.pick(&shades), dice.roll(150));
            parts.push_str(&format!(
                r#"<circle id="{name}" cx="{x}" cy="50" r="20" fill="{shade}"/>"#
            ));
        }
    }
    let file = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">{parts}</svg>"#
    );
    ReadDrawing::read(
        Path::new("/art/random.svg"),
        file.as_bytes(),
        &fonts_with(None),
    )
    .unwrap()
}

/// Правит случайный рисунок открытого монтажа. Пока их нет, ввозит первый.
pub(super) fn edit_drawing(window: &mut Window, dice: &mut Dice) -> String {
    let version = read(dice);
    let document = window.app().document();
    let known = document.drawings().map(|(compound, file)| {
        let drawing = version.instead_of(file);
        (compound.id(), drawing)
    });
    let known: Vec<_> = known.collect();
    let roll = dice.roll(8);
    if known.is_empty() || roll == 0 {
        let drawing = version.fitted(document.settings().frame_size(), 0.6);
        return apply(
            window,
            EditorCommand::Compound(CompoundEdit::AddDrawing {
                drawing: Box::new(drawing),
                length: seconds(3.0),
            }),
        );
    }
    let (compound, drawing) = known[dice.roll(known.len())].clone();
    let painted = document.tracks().iter().flat_map(|track| track.clips());
    let painted: Vec<&Clip> = painted.filter(|clip| clip.repaint().is_some()).collect();
    if roll <= 2 || painted.is_empty() {
        return place(window, dice, compound);
    }
    let clip = painted[dice.roll(painted.len())];
    let shades = clip.compound().map(|inside| document.palette(inside, None));
    let paints = shades.into_iter().flatten().filter_map(|it| it.shade.id());
    let paints: Vec<Id> = paints.collect();
    let color = KnobValue::Color([dice.between(0.0, 1.0), 0.5, 0.2, 1.0]);
    let command = match (roll, paints.is_empty()) {
        (3, _) => EditorCommand::Compound(CompoundEdit::UpdateDrawing {
            compound,
            drawing: Box::new(drawing),
        }),
        (4, _) => EditorCommand::Compound(CompoundEdit::FollowFile {
            compound,
            is_followed: dice.roll(2) == 0,
        }),
        (5, _) | (_, true) => EditorCommand::ResetPaint { clip: clip.id() },
        (6, _) => EditorCommand::RepaintClip {
            clip: clip.id(),
            colors: [(dice.pick(&paints), color)].into(),
        },
        _ => EditorCommand::SetClipKeyframe {
            clip: clip.id(),
            parameter: KeyframeParameter::Paint(dice.pick(&paints)),
            at: seconds(f64::from(dice.between(0.0, 2.0))),
            value: color,
        },
    };
    apply(window, command)
}

fn place(window: &mut Window, dice: &mut Dice, compound: CompoundId) -> String {
    let edit = dice.pick(&[SourceEdit::Insert, SourceEdit::Append, SourceEdit::Connect]);
    window
        .app()
        .place_material(Material::Compound(compound), edit);
    window.settle();
    format!("place drawing {compound:?} {edit:?}")
}

fn apply(window: &mut Window, command: EditorCommand) -> String {
    let told = format!("{command:?}");
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    told
}
