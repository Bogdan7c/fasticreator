//! Стирающая клавиша читается в свой черёд.
//!
//! Медленный кадр приносит несколько нажатий разом, а окно разбирает их не в порядке прихода: Escape раньше сочетаний, сочетания раньше
//! щелчков по панелям, а сами сочетания в порядке своей таблицы. Щёлкнули по метке и нажали Delete — стирался клип, выбранный до метки.
//! Поэтому Delete и Cut получают кадр, в котором кроме них никто ничего не выбирает, и приходят после кадра, в котором выбранное к ним
//! успели нарисовать. Нажатое позже ждёт вместе с ними, и порядок нажатий не меняется.
//!
//! Крючок ввода egui — единственное место, где это можно сделать: щелчки egui разбирает до того, как окно получает слово.
use crate::ui::editor_request::erases_chosen;
use egui::{Context, Event, Key, RawInput};
use std::collections::HashSet;

#[derive(Default)]
struct KeysInTurn {
    /// Нажатия, которые ждут следующего кадра, в порядке прихода.
    waiting: Vec<Event>,
    /// В прошлом кадре могли что-то выбрать: нарисуют это только в следующем.
    has_just_chosen: bool,
}

/// Что нажатие значит для очереди.
enum Weight {
    /// Стирает выбранное.
    Erases,
    /// Может выбрать или снять выбор.
    Chooses,
    /// Ни то ни другое: движение указателя, отпущенная клавиша, буквы набора.
    Passes,
}

/// Что из пришедшего достаётся этому кадру.
struct Turn {
    /// Сколько нажатий с начала очереди.
    length: usize,
    /// Выбирает ли из них что-нибудь.
    chooses: bool,
}

impl Turn {
    /// `held` — клавиши, которые уже держат: повтор удерживаемой egui отмечает позже нас, а он ничего не выбирает и не стирает.
    fn of(events: &[Event], mut held: HashSet<Key>, has_just_chosen: bool) -> Self {
        let (mut chooses, mut erases) = (false, false);
        for (length, event) in events.iter().enumerate() {
            match weight(event, &mut held) {
                Weight::Erases if has_just_chosen || chooses || erases => {
                    return Self { length, chooses };
                }
                Weight::Erases => erases = true,
                Weight::Chooses if erases => return Self { length, chooses },
                Weight::Chooses => chooses = true,
                Weight::Passes => {}
            }
        }
        let length = events.len();
        Self { length, chooses }
    }
}

fn weight(event: &Event, held: &mut HashSet<Key>) -> Weight {
    if let Event::Key { key, pressed, .. } = event {
        if !*pressed {
            held.remove(key);
            return Weight::Passes;
        }
        if !held.insert(*key) {
            return Weight::Passes;
        }
    }
    if erases_chosen(event) {
        return Weight::Erases;
    }
    match event {
        Event::Key { .. }
        | Event::PointerButton { .. }
        | Event::Touch { .. }
        | Event::AccessKitActionRequest(_)
        | Event::Copy
        | Event::Paste(_) => Weight::Chooses,
        _ => Weight::Passes,
    }
}

impl egui::Plugin for KeysInTurn {
    fn debug_name(&self) -> &'static str {
        "erasing keys in turn"
    }

    fn input_hook(&mut self, context: &Context, input: &mut RawInput) {
        let mut events = std::mem::take(&mut self.waiting);
        events.append(&mut input.events);
        let held = context.input(|input| input.keys_down.iter().copied().collect());
        let turn = Turn::of(&events, held, self.has_just_chosen);
        self.waiting = events.split_off(turn.length);
        self.has_just_chosen = turn.chooses;
        if !self.waiting.is_empty() {
            // Без новых событий окно не проснётся само, а нажатое ждёт.
            context.request_repaint();
        }
        input.events = events;
    }
}

/// Встаёт на ввод окна. Второй раз на том же окне ничего не делает.
pub(super) fn install(context: &Context) {
    if context.with_plugin(|_: &mut KeysInTurn| ()).is_none() {
        context.add_plugin(KeysInTurn::default());
    }
}

/// Ждут ли нажатия своего кадра. Человек их уже сделал, глядя на то, что на экране сейчас.
pub(super) fn is_waiting(context: &Context) -> bool {
    let waiting = context.with_plugin(|own: &mut KeysInTurn| !own.waiting.is_empty());
    waiting.unwrap_or(false)
}

#[cfg(test)]
#[path = "keys_in_turn_tests.rs"]
mod tests;
