//! Ряды и плашки руками: кнопка столбика и плашка, уведённая под буквы.
use super::{
    editing_tests::{Window, seconds},
    mask_tests::drag,
};
use crate::{
    editor::{EditorCommand, PhysicsEdit},
    model::{
        mask::MaskVector,
        physics::{LinkKind, Physics, PhysicsRole},
        project::{ClipContent, ClipSpec, TrackKind},
        shape::{LineEnd, Shape, ShapeKind},
        time::{Time, TimeRange},
    },
};
use egui::{Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;

fn connect(window: &mut Window, spec: impl FnOnce(TimeRange) -> ClipSpec) {
    let span = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let spec = spec(span);
    window
        .app()
        .apply_command(EditorCommand::ConnectClip { spec });
    window.settle();
}

/// Плашку тянут под все дорожки. Она встаёт на свою, под буквами и над видео, а не поверх титра.
#[test]
fn a_plate_dragged_below_the_titles_gets_its_own_track() {
    let mut window = Window::new();
    connect(&mut window, |span| ClipSpec::text("Name", "Anna", span));
    connect(&mut window, |span| {
        ClipSpec::shape(Shape::new(ShapeKind::Rectangle), span)
    });
    let kinds = |window: &mut Window| {
        let tracks = window.app().document().tracks().to_vec();
        let of = |track: &crate::model::project::Track| (track.kind(), track.clips().len());
        tracks.iter().map(of).collect::<Vec<_>>()
    };
    let before = kinds(&mut window);
    assert_eq!(before[..2], [(TrackKind::Text, 1), (TrackKind::Text, 1)]);
    // То же имя стоит и в инспекторе: клипы лежат в нижней половине окна.
    let plate = window
        .harness
        .get_all_by_label_contains("Rectangle")
        .map(|node| node.rect())
        .find(|rect| rect.top() > 440.0)
        .unwrap()
        .center();
    drag(&mut window, plate, Vec2::new(0.0, 260.0));
    assert_eq!(kinds(&mut window), before);
    let tracks = window.app().document().tracks();
    let is_title =
        |clip: &crate::model::project::Clip| matches!(clip.content(), ClipContent::Text { .. });
    assert!(is_title(&tracks[0].clips()[0]));
    assert!(tracks[1].clips()[0].shape().is_some());
    assert_eq!(tracks[1].clips()[0].start(), Time::ZERO);
}

/// Выбирает в списке соседей строку `row`.
fn stand_next_to(window: &mut Window, row: &str) {
    let list = |window: &Window, act: fn(&egui_kittest::Node<'_>)| {
        let line = window.harness.get_by_label("Next to").rect().center().y;
        let mut lists = window.harness.get_all_by_role(Role::ComboBox);
        let list = lists.find(|list| list.rect().y_range().contains(line));
        act(&list.expect("список соседей"));
    };
    list(window, |list| list.scroll_to_me());
    window.settle();
    list(window, |list| list.click());
    window.settle();
    let rows = window.harness.get_all_by_role_and_label(Role::Button, row);
    // Строка списка открыта последней, а такое же имя стоит на клипе.
    rows.last().unwrap().click();
    window.settle();
}

/// Верёвка держится за плашку, а плашку ставят рядом с верёвкой: каждая ждёт места другой. Окно живо, обе стоят, где стояли, и сказано почему.
/// Связь сняли — строки больше нет.
#[test]
fn clips_that_wait_for_each_other_say_so() {
    let mut window = Window::new();
    let rope = Physics::new(PhysicsRole::Link(LinkKind::Rope));
    connect(&mut window, |span| {
        ClipSpec::shape(Shape::new(ShapeKind::Line), span).with_physics(rope)
    });
    connect(&mut window, |span| {
        ClipSpec::shape(Shape::new(ShapeKind::Rectangle), span)
    });
    let named = |window: &mut Window, name: &str| {
        let tracks = window.app().document().tracks().iter();
        let mut clips = tracks.flat_map(|track| track.clips());
        clips.find(|clip| clip.name() == name).unwrap().id()
    };
    let (rope, plate) = (named(&mut window, "Line"), named(&mut window, "Rectangle"));
    let grip = PhysicsEdit::Grip {
        end: LineEnd::Start,
        held: Some((plate, MaskVector::ZERO)),
        seen_at: Time::ZERO,
    };
    let clip = rope;
    window
        .app()
        .apply_command(EditorCommand::EditPhysics { clip, edit: grip });
    window.app().state.select_clip(plate);
    window.settle();
    let says = |window: &Window| {
        let line = "wait for each other, so they stay where they were put";
        window.harness.query_by_label_contains(line).is_some()
    };
    assert!(!says(&window));
    stand_next_to(&mut window, "Line");
    assert!(
        window
            .app()
            .document()
            .clip(plate)
            .unwrap()
            .beside()
            .is_some()
    );
    assert!(says(&window), "о круге не сказано");
    stand_next_to(&mut window, "On its own");
    assert!(!says(&window), "круга уже нет");
}
