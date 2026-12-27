//! То, что программа меняет сама, правкой не считается: дрожь округления и подписи «Pin 1», «Zone 2».
use super::{
    pairs::{met, scene, turn},
    *,
};
use crate::{
    editor::{CopiesEdit, PinEdit},
    model::{
        clip_style::StyleEdit,
        keyframe::StyleParameter,
        mask::MaskVector,
        project::{Clip, Place},
    },
};

fn applied(document: &Project, command: EditorCommand) -> Project {
    let mut controller = EditorController::new(document.clone());
    controller.apply(Place::MAIN, command).unwrap();
    controller.confirmed_document().clone()
}

fn different(labels: impl Iterator<Item = u64>, count: usize) {
    let mut labels: Vec<u64> = labels.collect();
    labels.sort_unstable();
    let numbers: Vec<u64> = (1..=count as u64).collect();
    assert_eq!(labels, numbers, "подписи идут подряд и не повторяются");
}

/// Каждый приколол по булавке и поставил по зоне: у обоих они первые, а вместе им нужны разные подписи.
#[test]
fn new_things_of_two_are_labelled_apart() {
    let scene = scene();
    let title = scene.title;
    let repeat = CopiesEdit::Add(Box::default());
    let repeat = EditorCommand::EditCopies {
        clip: title,
        edit: repeat,
    };
    let document = applied(&scene.document, repeat);
    let both = |x: f32| {
        let place = MaskVector::new(x, 0.0);
        let pin = PinEdit::Add {
            place,
            at: Time::ZERO,
        };
        let zone = CopiesEdit::AddZone {
            place,
            radius: 40.0,
        };
        EditorCommand::Group(vec![
            EditorCommand::EditPins {
                clip: title,
                edit: pin,
            },
            EditorCommand::EditCopies {
                clip: title,
                edit: zone,
            },
        ])
    };
    let merged = met(&document, [10.0, 60.0].map(|x| (Place::MAIN, both(x)))).unwrap();
    let title: &Clip = merged.clip(title).unwrap();
    let pins = title.pins().unwrap();
    different(pins.numbers().map(|pin| pins.pin_label(pin)), 2);
    let zones = title.copies().unwrap().labelled_zones();
    different(zones.map(|(_, label)| label), 2);
    assert_eq!(merged.breaches(), []);
}

/// Середину титра меряют заново после каждой правки, и последний знак у места дрожит. Чужому переносу это не мешает.
#[test]
fn a_tremble_of_the_last_digit_is_not_an_edit() {
    let scene = scene();
    let title = scene.title;
    let still = turn(title, StyleParameter::PositionX, 77.260_26);
    let document = applied(&scene.document, still);
    let trembled = EditorCommand::EditClipStyle {
        clip: title,
        edits: vec![
            StyleEdit::Number(StyleParameter::Opacity, 40.0),
            StyleEdit::Number(StyleParameter::PositionX, 77.260_25),
        ],
    };
    let moved = turn(title, StyleParameter::PositionX, 10.0);
    let edits = [trembled, moved].map(|edit| (Place::MAIN, edit));
    let merged = met(&document, edits).unwrap();
    let style = merged.clip(title).unwrap().style();
    assert_eq!((style.opacity, style.pos_x), (40.0, 10.0));
    // А два настоящих переноса спорят.
    let moved = [80.0, 10.0].map(|x| turn(title, StyleParameter::PositionX, x));
    assert!(met(&document, moved.map(|edit| (Place::MAIN, edit))).is_err());
}
