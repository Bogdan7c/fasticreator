//! Растянутая графика руками: клип тянут за край, а внутри двигают отметки появления и ухода.
use super::{
    editing_tests::{Window, seconds},
    mask_tests::drag,
    sound_tests::undo,
};
use crate::{
    editor::{CompoundEdit, EditorCommand},
    model::{
        ids::{ClipId, CompoundId},
        motion::{Edge, MotionKind, MovePreset, Subject},
        project::{ClipEdge, ClipSpec, EndLengths, LinkPolicy, MotionEdit, SequenceId, TrackKind},
        shape::{Shape, ShapeKind},
        time::{Time, TimeRange},
    },
};
use egui::{Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;

/// Графика на четыре секунды: звезда появляется за секунду и за секунду уходит.
fn graphic() -> (Window, ClipId, CompoundId) {
    let mut window = Window::new();
    let span = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Star), span);
    window
        .app()
        .apply_command(EditorCommand::ConnectClip { spec });
    let star = window.clips(TrackKind::Text)[0].id();
    for edge in Edge::BOTH {
        let mut movement = MovePreset::Pop.movement(Subject::Picture);
        movement.duration = seconds(1.0);
        let kind = MotionKind::Move { edge, movement };
        let edit = MotionEdit::Add(kind);
        window
            .app()
            .apply_command(EditorCommand::EditClipMotion { clip: star, edit });
    }
    let fold = CompoundEdit::Fold {
        clips: vec![star],
        links: LinkPolicy::PreserveLinks,
        center: None,
    };
    window.app().apply_command(EditorCommand::Compound(fold));
    let copy = window.clips(TrackKind::Text)[0];
    let (clip, compound) = (copy.id(), copy.compound().unwrap());
    window.app().state.select_clip(clip);
    window.settle();
    (window, clip, compound)
}

fn center(window: &Window, label: &str) -> Pos2 {
    window.harness.get_by_label(label).rect().center()
}

#[test]
fn a_stretched_graphic_keeps_its_exit_and_is_undone_at_once() {
    let (mut window, clip, _) = graphic();
    let trim = EditorCommand::TrimClip {
        clip,
        edge: ClipEdge::End,
        at: seconds(9.0),
    };
    window.app().apply_command(trim);
    window.settle();
    let star = |window: &mut Window| {
        let document = window.app().document();
        let copy = document.clip(clip).unwrap();
        let own = document.content_of(copy, Time::ZERO)?;
        let star = own.tracks().iter().flat_map(|track| track.clips()).next();
        star.map(|star| (star.end(), star.motions().active().count()))
    };
    // Уход держится за конец звезды, а она кончается вместе с клипом.
    assert_eq!(star(&mut window), Some((seconds(9.0), 2)));
    undo(&mut window);
    assert_eq!(star(&mut window), None);
}

/// Отметку тянут внутри графики, двойной щелчок возвращает её под содержимое.
#[test]
fn the_marks_inside_a_graphic_are_dragged() {
    let (mut window, _, compound) = graphic();
    let ends = |window: &mut Window| window.app().document().graphic_ends(compound).unwrap();
    let one = EndLengths {
        entrance: seconds(1.0),
        exit: seconds(1.0),
    };
    assert_eq!(ends(&mut window), one);
    window.app().open_sequence(SequenceId::Compound(compound));
    window.settle();
    let mark = center(&window, "End of the entrance");
    let away = center(&window, "Start of the exit") - mark;
    drag(&mut window, mark, Vec2::new(away.x / 2.0, 0.0));
    window.settle();
    let moved = ends(&mut window);
    assert!(
        (moved.entrance.as_secs_f64() - 2.0).abs() < 0.1,
        "{moved:?}"
    );
    assert_eq!(moved.exit, one.exit);
    undo(&mut window);
    assert_eq!(ends(&mut window), one);
}
