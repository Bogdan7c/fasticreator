//! Виды графики руками: кнопка нового, чипы, правка в виде и выбор снаружи.
use super::{
    editing_tests::{Window, seconds},
    sound_tests::undo,
};
use crate::{
    editor::{CompoundEdit, EditorCommand},
    model::{
        ids::{ClipId, CompoundId},
        project::{ClipSpec, LinkPolicy, LookEdit, SequenceId, TrackKind},
        shape::{Shape, ShapeEdit, ShapeKind, ShapeKnob},
        time::{Time, TimeRange},
    },
};
use egui_kittest::kittest::Queryable as _;
use property::KnobValue;

const CREAM: KnobValue = KnobValue::Color([0.95, 0.94, 0.9, 1.0]);

/// Графика из одной плашки, открытая изнутри.
fn open_graphic() -> (Window, ClipId, ClipId, CompoundId) {
    let mut window = Window::new();
    let span = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), span);
    window
        .app()
        .apply_command(EditorCommand::ConnectClip { spec });
    let plate = window.clips(TrackKind::Text)[0].id();
    let fold = CompoundEdit::Fold {
        clips: vec![plate],
        links: LinkPolicy::PreserveLinks,
        center: None,
    };
    window.app().apply_command(EditorCommand::Compound(fold));
    let copy = window.clips(TrackKind::Text)[0];
    let (copy, compound) = (copy.id(), copy.compound().unwrap());
    window.app().open_compound_clip(copy);
    window.settle();
    (window, copy, plate, compound)
}

fn paint(window: &mut Window, clip: ClipId, knob: ShapeKnob, value: KnobValue) {
    let edit = ShapeEdit::Values([(knob.id(), value)].into());
    window
        .app()
        .apply_command(EditorCommand::EditClipShape { clip, edit });
    window.settle();
}

fn fill(window: &mut Window, clip: ClipId) -> KnobValue {
    let clip = window.app().document().clip(clip).unwrap();
    let shape = clip.shape().unwrap();
    shape.constant(ShapeKnob::FillColor.id()).unwrap().clone()
}

fn shows(window: &Window, label: &str) -> bool {
    window.harness.query_by_label(label).is_some()
}

#[test]
fn a_new_look_opens_and_keeps_its_own_color() {
    let (mut window, copy, plate, _) = open_graphic();
    let usual = fill(&mut window, plate);
    window.click("New look");
    assert!(shows(&window, "Look 1") && shows(&window, "Look 2"));
    window.app().state.select_clip(plate);
    window.settle();
    assert!(!shows(&window, "Different in “Look 2”"));
    paint(&mut window, plate, ShapeKnob::FillColor, CREAM);
    assert!(shows(&window, "Different in “Look 2”"));
    window.click("Look 1");
    assert_eq!(fill(&mut window, plate), usual);
    assert!(!shows(&window, "Different in “Look 2”"));
    window.click("Look 2");
    assert_eq!(fill(&mut window, plate), CREAM);

    // Снаружи копия показывает первый вид, пока ей не выбрали другой.
    window.app().open_sequence(SequenceId::Root);
    window.app().state.select_clip(copy);
    window.settle();
    assert!(shows(&window, "Look"));
}

/// Сброс возвращает к первому виду, а не к заводскому значению.
#[test]
fn reset_takes_the_value_of_the_first_look() {
    let (mut window, _, plate, _) = open_graphic();
    paint(&mut window, plate, ShapeKnob::FillColor, CREAM);
    window.click("New look");
    window.app().state.select_clip(plate);
    let red = KnobValue::Color([1.0, 0.0, 0.0, 1.0]);
    paint(&mut window, plate, ShapeKnob::FillColor, red);
    window.click("Reset Fill color");
    window.settle();
    assert_eq!(fill(&mut window, plate), CREAM);
    assert!(!shows(&window, "Different in “Look 2”"));
    paint(&mut window, plate, ShapeKnob::Corners, 30.0.into());
    window.click("Reset");
    window.settle();
    assert!(!shows(&window, "Different in “Look 2”"));
}

/// Копия со светлым видом открывается сразу в нём. Отмена возвращает и правку, и вид, где её сделали.
#[test]
fn a_copy_opens_in_the_look_it_shows() {
    let (mut window, copy, plate, _) = open_graphic();
    window.click("New look");
    paint(&mut window, plate, ShapeKnob::FillColor, CREAM);
    window.app().open_sequence(SequenceId::Root);
    let (knob, look) = {
        let document = window.app().document();
        let clip = document.clip(copy).unwrap();
        let compound = document.compound(clip.compound().unwrap()).unwrap();
        (
            clip.outside().unwrap().face()[0].id,
            compound.looks()[1].id(),
        )
    };
    let choice = crate::model::outside::OutsideValue::Knob(KnobValue::Choice(look));
    let edit = crate::model::project::OutsideEdit::Put(vec![(knob, choice)]);
    window
        .app()
        .apply_command(EditorCommand::EditOutside { clip: copy, edit });
    window.app().open_compound_clip(copy);
    window.settle();
    let worn = |window: &mut Window| window.app().document().viewpoint().look;
    assert_eq!(worn(&mut window), Some(look));
    assert_eq!(fill(&mut window, plate), CREAM);
    paint(&mut window, plate, ShapeKnob::Corners, 12.0.into());
    window.click("Look 1");
    undo(&mut window);
    assert_eq!(worn(&mut window), Some(look));
}

/// В тесном просмотре вместо ряда кнопок одна, и через неё можно открыть любой вид.
#[test]
fn many_looks_fold_into_a_list() {
    let (mut window, _, _, compound) = open_graphic();
    window.click("New look");
    for index in 0..9 {
        let look = window.app().document().viewpoint().look.unwrap();
        let name = format!("A rather long name {index}");
        for edit in [
            LookEdit::Rename { look, name },
            LookEdit::Add { like: None },
        ] {
            let edit = CompoundEdit::Look { compound, edit };
            window.app().apply_command(EditorCommand::Compound(edit));
        }
        window.settle();
    }
    assert!(!shows(&window, "Look 1"));
    let shown = window
        .app()
        .document()
        .worn_look()
        .unwrap()
        .name()
        .to_owned();
    window.click(&shown);
    window.click("Look 1");
    // Первый вид — само содержимое, отдельно его никто не «носит».
    assert!(window.app().document().worn_look().is_none());
    assert!(shows(&window, "Look 1"));
}
