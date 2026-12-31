//! Как очередь делит пришедшее на кадры. Что из этого выходит на экране, проверяет `delete_tests/same_frame.rs`.
use super::*;
use crate::app::window_desk::has_person_acted;
use egui::{Modifiers, PointerButton, Pos2};

fn key(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn button(pressed: bool) -> Event {
    Event::PointerButton {
        pos: Pos2::ZERO,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// Прогоняет пришедшее кадр за кадром и отдаёт, что досталось каждому.
fn frames(events: Vec<Event>) -> Vec<Vec<Event>> {
    let context = Context::default();
    install(&context);
    let mut incoming = events;
    let mut frames = Vec::new();
    for _ in 0..8 {
        let input = RawInput {
            events: std::mem::take(&mut incoming),
            ..Default::default()
        };
        let mut seen = Vec::new();
        context
            .run_ui(input, |ui| {
                seen = ui.input(|input| input.raw.events.clone());
            })
            .drop_without_applying_deltas();
        frames.push(seen);
        if !is_waiting(&context) {
            break;
        }
    }
    frames
}

#[test]
fn an_erasing_key_alone_is_not_held_back() {
    let stroke = vec![key(Key::Delete, true), key(Key::Delete, false)];
    assert_eq!(frames(stroke.clone()), [stroke]);
}

/// Щелчок, Delete, щелчок: три кадра, а между первыми двумя ещё один пустой, чтобы выбранное нарисовали.
#[test]
fn a_click_is_shown_before_the_key_after_it_is_read() {
    let click = [button(true), button(false)];
    let delete = [key(Key::Delete, true), key(Key::Delete, false)];
    let events = [click.as_slice(), &delete, &click].concat();
    let expected = [click.to_vec(), Vec::new(), delete.to_vec(), click.to_vec()];
    assert_eq!(frames(events), expected);
}

#[test]
fn every_erasing_press_gets_its_own_frame() {
    let cut = Event::Cut;
    let delete = key(Key::Delete, true);
    let events = vec![delete.clone(), cut.clone()];
    assert_eq!(frames(events), [vec![delete], vec![cut]]);
}

/// Удерживаемая клавиша повторяется чаще кадров: повторы ничего не стирают и не копятся.
#[test]
fn a_held_key_does_not_queue_up() {
    let held = vec![
        key(Key::Backspace, true),
        key(Key::Backspace, true),
        key(Key::Backspace, true),
    ];
    // Повторы egui помечает сам, поэтому сравнивают их число, а не сами нажатия.
    let frames: Vec<_> = frames(held).iter().map(Vec::len).collect();
    assert_eq!(frames, [3]);
}

/// Пока нажатие ждёт, просьбы программ ждут тоже: человек нажимал, глядя на прежний экран.
#[test]
fn a_waiting_key_still_counts_as_the_person_acting() {
    let context = Context::default();
    install(&context);
    let input = RawInput {
        events: vec![button(true), button(false), key(Key::Delete, true)],
        ..Default::default()
    };
    context.run_ui(input, |_| {}).drop_without_applying_deltas();
    let mut has_acted = false;
    context
        .run_ui(RawInput::default(), |ui| {
            has_acted = has_person_acted(ui.ctx());
        })
        .drop_without_applying_deltas();
    assert!(has_acted);
}
