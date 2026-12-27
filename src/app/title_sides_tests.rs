//! Ширина строки титра рукой, прямо в плеере.
use super::{editing_tests::Window, mask_tests::drag, sound_tests::undo};
use crate::{
    editor::EditorCommand,
    model::{text::TextEdit, time::Time},
};
use egui::Pos2;
use egui_kittest::kittest::Queryable as _;

fn center(window: &Window, label: &str) -> Pos2 {
    window.harness.get_by_label(label).rect().center()
}

/// Край титра тянут рукой: строка кончается под ней, буквы переносятся и остаются прежнего размера.
#[test]
fn the_edge_of_a_title_sets_where_the_line_ends() {
    let mut window = Window::new();
    window.app().create_title();
    window.settle();
    let clip = window.app().state.selection().clips()[0];
    let write = TextEdit::Write("One two three four".to_owned());
    let edit = EditorCommand::EditClipText { clip, edit: write };
    window.app().apply_command(edit);
    window.settle();
    let area = |window: &mut Window| {
        let document = &window.app().controller.known();
        crate::engine::area_on_frame(
            document,
            &[clip],
            document.shown_time(Time::ZERO),
            document.knowledge(),
        )
        .unwrap()
    };
    let room = |window: &mut Window| {
        let document = window.app().document();
        let title = document.clip(clip).unwrap().text_presentation();
        title.unwrap().style().room
    };
    let (before, usual) = (area(&mut window), room(&mut window));
    let (left, right) = (
        center(&window, "Text: left edge"),
        center(&window, "Text: right edge"),
    );
    let inward = (left - right) / 4.0;
    drag(&mut window, right, inward);
    window.settle();
    let (narrow, shorter) = (area(&mut window), room(&mut window));
    assert!(shorter.longest < usual.longest);
    // Титр держится за середину: другой край ушёл навстречу.
    let wanted = before.size.x / 2.0;
    assert!(narrow.size.x <= wanted + 4.0, "{narrow:?} вместо {wanted}");
    assert!(narrow.size.y > before.size.y * 1.5, "строк стало больше");
    assert!((narrow.center.x - before.center.x).abs() < 1.0);
    undo(&mut window);
    assert_eq!(room(&mut window), usual);
}
