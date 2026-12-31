//! Разговоры из `docs/core/clients.md` повторяются против настоящей службы слово в слово: описание не расходится с делом.
//!
//! Разговоры, помеченные `dialog with a window`, повторяет проверка живого окна: `src/app/window_tests`.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use service::{
    dialogs::{dialogs, repeat},
    *,
};

#[test]
fn every_conversation_of_the_guide_is_true() {
    let machine = Machine::new("guide");
    let (connector, secret) = machine.connector(&["--level", "edit"]);
    let dialogs = dialogs("dialog");
    assert!(dialogs.len() >= 6, "разговоров мало: {}", dialogs.len());
    let service = machine.serve(None);
    repeat(dialogs, &service.address, (&connector, &secret));
}

/// Кадр и числа в описании посчитаны по-настоящему: проект с белым прямоугольником и тоном, видеокарта — какая есть.
#[test]
fn the_conversations_about_a_frame_and_its_numbers_are_true() {
    let machine = Machine::new("guide-frame");
    let (connector, secret) = machine.connector(&["--level", "edit"]);
    let dialogs = dialogs("dialog with a card");
    assert_eq!(dialogs.len(), 2);
    let service = machine.serve_on_a_card(Some(&machine.film_with_a_tone()));
    repeat(dialogs, &service.address, (&connector, &secret));
}

/// Падение посчитано по-настоящему, а записи о нём открывает право глубже обычного.
#[test]
fn the_conversation_about_a_fall_is_true() {
    let machine = Machine::new("guide-fall");
    let (connector, secret) = machine.connector(&["--level", "edit", "--diagnostics"]);
    let dialogs = dialogs("dialog with a fall");
    assert_eq!(dialogs.len(), 1);
    let service = machine.serve_on_a_card(Some(&machine.film_with_a_fall()));
    repeat(dialogs, &service.address, (&connector, &secret));
}

/// Настройки открывает только своё право: ни одна ступень его не даёт.
#[test]
fn the_conversation_about_the_settings_is_true() {
    let machine = Machine::new("guide-settings");
    let (connector, secret) = machine.connector(&["--level", "watch", "--change-settings"]);
    let dialogs = dialogs("dialog with the settings");
    assert_eq!(dialogs.len(), 1);
    let service = machine.serve(None);
    repeat(dialogs, &service.address, (&connector, &secret));
}

/// И полки человека: менять их ступень `edit` тоже не даёт.
#[test]
fn the_conversation_about_the_shelves_is_true() {
    let machine = Machine::new("guide-shelves");
    let (connector, secret) = machine.connector(&["--level", "watch", "--change-shelves"]);
    let dialogs = dialogs("dialog with the shelves");
    assert_eq!(dialogs.len(), 1);
    let service = machine.serve(None);
    repeat(dialogs, &service.address, (&connector, &secret));
}
