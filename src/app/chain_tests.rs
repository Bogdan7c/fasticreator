//! Длинная цепочка ([`chains`](crate::test_support::chains)) в настоящем окне.
use super::{editing_tests::Window, *};
use crate::{
    editor::EditorCommand,
    model::{
        clip_style::StyleEdit,
        keyframe::StyleParameter,
        time::{TICKS_PER_SECOND, Time},
    },
    project_file::load_document,
    test_support::{
        TempDir,
        chains::{chain_file, clip_id, middles},
        clip_searches,
    },
};
use egui::{Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;

/// Окно с цепочкой, где выделена последняя плашка: о ней инспектор и плеер спрашивают каждый кадр.
fn opened(length: usize) -> Window {
    let folder = TempDir::new("chain-window");
    let path = folder.path().join("chain.fcreator");
    std::fs::write(&path, chain_file(length)).unwrap();
    let document = load_document(&path).unwrap().document;
    let mut window = Window::new();
    window.app().replace_document(document, DocumentOrigin::New);
    window.app().state.select_clip(clip_id(length - 1));
    window.settle();
    window
}

/// Тысяча плашек открывается, инспектор показывает соседа последней, а правка первой увозит всю цепочку и отменяется.
#[test]
fn a_thousand_plates_open_in_the_window_and_are_edited() {
    const LENGTH: usize = 1_000;
    let mut window = opened(LENGTH);
    window.harness.get_by_label("Next to");
    let second = Time::from_ticks(TICKS_PER_SECOND);
    let last = |window: &mut Window| middles(window.app().document(), LENGTH, second)[LENGTH - 1];
    let before = last(&mut window);
    let edits = vec![StyleEdit::Number(StyleParameter::PositionX, 300.0)];
    let clip = clip_id(0);
    let command = EditorCommand::EditClipStyle { clip, edits };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    assert!((last(&mut window) - before - 300.0).abs() < 1.0);
    window.press(egui::Modifiers::CTRL, egui::Key::Z);
    assert!((last(&mut window) - before).abs() < 1.0);
}

/// Кадр окна под мышью ищет клип столько раз, сколько клипов есть, а не по разу на каждую пару: цепочка вдвое длиннее — и поисков вдвое больше.
#[test]
fn a_window_frame_over_a_chain_grows_evenly() {
    let searches = [100, 200].map(|length| {
        let mut window = opened(length);
        let over_frame = Pos2::new(680.0, 200.0);
        window.harness.hover_at(over_frame);
        window.settle();
        let before = clip_searches();
        window.harness.hover_at(over_frame + Vec2::new(3.0, 2.0));
        window.harness.step();
        // Один поиск проходит дорожки по очереди, а у каждой плашки дорожка своя.
        (clip_searches() - before) / length as u64
    });
    let [hundred, two_hundred] = searches;
    assert!(two_hundred <= hundred * 5 / 2, "{searches:?}");
}
