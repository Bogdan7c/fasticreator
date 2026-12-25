//! Ряды и плашки руками: кнопка столбика и плашка, уведённая под буквы.
use super::{
    editing_tests::{Window, seconds},
    mask_tests::drag,
};
use crate::{
    editor::EditorCommand,
    model::{
        project::{ClipContent, ClipSpec, TrackKind},
        shape::{Shape, ShapeKind},
        time::{Time, TimeRange},
    },
};
use egui::Vec2;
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
