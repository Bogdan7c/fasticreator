//! Выделенный отрезок: клавиши и мышь → полоса на таймлайне → вырезание и проигрывание.

use super::editing_tests::{PRIMARY, Window, seconds};
use crate::model::project::TrackKind;
use crate::model::time::TimeRange;
use egui::{Event, Key, Modifiers, Pos2, Vec2};

fn mark(window: &mut Window, start: f64, end: f64) {
    window.seek(start);
    window.press(Modifiers::NONE, Key::I);
    window.seek(end);
    window.press(Modifiers::NONE, Key::O);
}

fn range(window: &mut Window) -> Option<TimeRange> {
    window.app().selected_range()
}

#[test]
fn delete_cuts_the_range_out_of_every_track_in_one_step() {
    let mut window = Window::new();
    mark(&mut window, 2.0, 5.0);
    window.press(Modifiers::NONE, Key::Delete);
    // Магнит включён: монтаж смыкается, курсор стоит на новой склейке.
    window.assert_pairs(&[(0.0, 2.0), (2.0, 5.0)]);
    let rest = window.clips(TrackKind::Video)[1].source_start();
    assert_eq!(rest, seconds(5.0));
    assert_eq!(range(&mut window), None);
    assert_eq!(window.app().state.player.playhead(), seconds(2.0));
    window.press(Modifiers::CTRL, Key::Z);
    window.assert_pairs(&[(0.0, 8.0)]);
}

#[test]
fn without_the_magnet_delete_leaves_a_hole_and_shift_delete_closes_it() {
    let mut window = Window::new();
    window.app().state.timeline.toggle_main_magnet();
    mark(&mut window, 2.0, 5.0);
    window.press(Modifiers::NONE, Key::Delete);
    window.assert_pairs(&[(0.0, 2.0), (5.0, 8.0)]);
    mark(&mut window, 1.0, 5.0);
    window.press(Modifiers::SHIFT, Key::Delete);
    window.assert_pairs(&[(0.0, 1.0), (1.0, 4.0)]);
}

/// Вырезать из дыры нечего: окно говорит почему, отрезок остаётся размеченным, курсор стоит, лишнего шага отмены нет.
#[test]
fn delete_over_a_hole_changes_nothing() {
    let mut window = Window::new();
    window.app().state.timeline.toggle_main_magnet();
    mark(&mut window, 2.0, 5.0);
    window.press(Modifiers::NONE, Key::Delete);
    mark(&mut window, 3.0, 4.0);
    let marked = range(&mut window);
    window.seek(1.0);
    window.press(Modifiers::NONE, Key::Delete);
    window.assert_pairs(&[(0.0, 2.0), (5.0, 8.0)]);
    assert!(
        window.app().state.last_notice.is_some(),
        "отказ без причины"
    );
    assert!(marked.is_some());
    assert_eq!(range(&mut window), marked);
    assert_eq!(window.app().state.player.playhead(), seconds(1.0));
    window.press(Modifiers::CTRL, Key::Z);
    window.assert_pairs(&[(0.0, 8.0)]);
}

#[test]
fn selected_clip_wins_over_the_range() {
    let mut window = Window::new();
    window.seek(4.0);
    window.press(Modifiers::CTRL, Key::B);
    mark(&mut window, 1.0, 2.0);
    let first = window.video(0);
    window.app().state.select_clip(first);
    window.press(Modifiers::NONE, Key::Delete);
    window.assert_pairs(&[(0.0, 4.0)]);
    assert!(
        range(&mut window).is_some(),
        "отрезок пропал вместе с клипом"
    );
}

#[test]
fn range_plays_once_and_stops_on_its_end() {
    let mut window = Window::new();
    window.press(Modifiers::NONE, Key::Slash);
    assert!(
        window.app().state.last_notice.is_some(),
        "отказ без причины"
    );
    mark(&mut window, 2.0, 6.0);
    window.press(Modifiers::NONE, Key::Slash);
    assert!(window.app().state.player.is_playing());
    // Шаг окна — четверть секунды: отрезок кончится с запасом.
    for _ in 0..24 {
        window.harness.step();
    }
    assert!(!window.app().state.player.is_playing());
    assert_eq!(window.app().state.player.playhead(), seconds(6.0));
    window.press(Modifiers::SHIFT, Key::I);
    assert_eq!(window.app().state.player.playhead(), seconds(2.0));
    // Пауза посреди отрезка снимает остановку: дальше играет до конца монтажа.
    window.press(Modifiers::NONE, Key::Slash);
    window.press(Modifiers::NONE, Key::Space);
    window.press(Modifiers::NONE, Key::Space);
    for _ in 0..24 {
        window.harness.step();
    }
    assert!(window.app().state.player.playhead() > seconds(6.0));
}

#[test]
fn x_marks_the_clip_and_alt_x_clears() {
    let mut window = Window::new();
    window.seek(3.0);
    window.press(Modifiers::CTRL, Key::B);
    window.seek(5.0);
    window.app().state.clear_selection();
    window.press(Modifiers::NONE, Key::X);
    let expected = TimeRange::new(seconds(3.0), seconds(8.0)).unwrap();
    assert_eq!(range(&mut window), Some(expected));
    window.press(Modifiers::ALT, Key::X);
    assert_eq!(range(&mut window), None);
}

/// Тянет по линейке с Shift от одного момента до другого.
fn shift_drag(window: &mut Window, from: f64, to: f64) {
    let ruler = |window: &Window, at| {
        let clip = window.point_at(at);
        Pos2::new(clip.x, clip.y - 50.0)
    };
    let (from, to) = (ruler(window, from), ruler(window, to));
    let modifiers = Modifiers::SHIFT;
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers,
    };
    let events = [
        Event::ModifiersChanged(modifiers),
        Event::PointerMoved(from),
        button(from, true),
        Event::PointerMoved(from + Vec2::new(-20.0, 0.0)),
        Event::PointerMoved(to),
        button(to, false),
        Event::ModifiersChanged(Modifiers::NONE),
    ];
    for event in events {
        window.harness.event(event);
        window.harness.step();
    }
    window.settle();
}

#[test]
fn shift_drag_on_the_ruler_marks_a_range_and_keeps_the_playhead() {
    let mut window = Window::new();
    shift_drag(&mut window, 6.0, 2.0);
    let marked = range(&mut window).expect("отрезок не выделен");
    let near = |at: crate::model::time::Time, wanted: f64| (at.as_secs_f64() - wanted).abs() < 0.1;
    assert!(
        near(marked.start(), 2.0) && near(marked.end(), 6.0),
        "{marked:?}"
    );
    assert_eq!(window.app().state.player.playhead(), seconds(0.0));
}

#[test]
fn delete_after_marking_with_the_mouse_spares_the_marker() {
    let mut window = Window::new();
    window.press(Modifiers::NONE, Key::M);
    shift_drag(&mut window, 6.0, 2.0);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(window.app().document().markers().len(), 1);
    assert_eq!(
        window.clips(TrackKind::Video).len(),
        2,
        "отрезок не вырезан"
    );
}
