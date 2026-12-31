//! Стирающая клавиша и щелчок в новом месте читаются в свой черёд.
//!
//! Медленный кадр приносит несколько нажатий разом, а окно разбирает их не в порядке прихода: Escape раньше сочетаний, сочетания раньше
//! щелчков по панелям, а сами сочетания в порядке своей таблицы. Щёлкнули по метке и нажали Delete — стирался клип, выбранный до метки.
//! Поэтому Delete и Cut получают кадр, в котором кроме них никто ничего не выбирает, и приходят после кадра, в котором выбранное к ним
//! успели нарисовать. Нажатое позже ждёт вместе с ними, и порядок нажатий не меняется.
//!
//! Со щелчками то же: egui за кадр смотрит на одно место указателя, последнее, и щелчок по метке с щелчком по кнопке «Delete» разом
//! оба достались бы кнопке. Поэтому всё, что уводит указатель от отпущенной кнопки, ждёт следующего кадра. Щелчки в одном месте идут
//! вместе: из них складываются двойной и тройной, egui считает их по времени кадра, а цель у них одна.
//!
//! Крючок ввода egui — единственное место, где это можно сделать: щелчки egui разбирает до того, как окно получает слово.
use crate::ui::editor_request::erases_chosen;
use egui::{Context, Event, Key, Pos2, RawInput};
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
    /// `held` — клавиши, которые уже держат: повтор удерживаемой egui отмечает позже нас. `click_reach` — насколько указатель может
    /// отойти от щелчка и остаться в том же месте; это мера самого egui.
    fn of(
        events: &[Event],
        mut held: HashSet<Key>,
        has_just_chosen: bool,
        click_reach: f32,
    ) -> Self {
        let mut chooses = false;
        // Стирающее нажатие этого кадра и место, где в нём отпустили кнопку мыши.
        let mut erased: Option<&Event> = None;
        let mut released_at = None;
        for (length, event) in events.iter().enumerate() {
            if leaves_the_click(event, released_at, click_reach) {
                return Self { length, chooses };
            }
            match weight(event, &mut held) {
                // Удерживаемое Ctrl+X оконная система присылает одним «вырезать» за другим, без клавиши. Следом идущее — повтор.
                Weight::Erases if matches!((erased, event), (Some(Event::Cut), Event::Cut)) => {}
                Weight::Erases if has_just_chosen || chooses || erased.is_some() => {
                    return Self { length, chooses };
                }
                Weight::Erases => erased = Some(event),
                Weight::Chooses if erased.is_some() => return Self { length, chooses },
                Weight::Chooses => chooses = true,
                Weight::Passes => {}
            }
            if let Event::PointerButton {
                pos,
                pressed: false,
                ..
            } = event
            {
                released_at = Some(*pos);
            }
        }
        let length = events.len();
        Self { length, chooses }
    }
}

/// Уводит ли событие указатель от щелчка этого кадра: тогда щелчок разбирают без него.
fn leaves_the_click(event: &Event, released_at: Option<Pos2>, click_reach: f32) -> bool {
    let (Event::PointerMoved(pos) | Event::PointerButton { pos, .. } | Event::Touch { pos, .. }) =
        event
    else {
        return false;
    };
    released_at.is_some_and(|click| click.distance(*pos) > click_reach)
}

fn is_focus_loss(event: &Event) -> bool {
    matches!(event, Event::WindowFocused(false))
}

/// Стирающее, нажатое до ухода фокуса, но так и не дождавшееся своего кадра, не исполняют: что человек к этому времени видел, уже
/// не узнать.
fn forget_erasing_left_behind(waiting: &mut Vec<Event>) {
    let Some(lost) = waiting.iter().rposition(is_focus_loss) else {
        return;
    };
    let pressed_later = waiting.split_off(lost);
    waiting.retain(|event| !erases_chosen(event));
    waiting.extend(pressed_later);
}

fn weight(event: &Event, held: &mut HashSet<Key>) -> Weight {
    // Вместе с фокусом уходят и удерживаемые клавиши: их отпускания достанутся другому окну.
    if is_focus_loss(event) {
        held.clear();
    }
    if let Event::Key { key, pressed, .. } = event {
        if !*pressed {
            held.remove(key);
            return Weight::Passes;
        }
        // Повтор удерживаемой стирающей клавиши ничего не стирает. Повторы прочих исполняются: отмена возвращает и выбирает.
        let is_repeat = !held.insert(*key);
        if is_repeat && erases_chosen(event) {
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
        // Ждавшее к уходу фокуса не исполняют, даже если его черёд как раз подошёл.
        if input.events.iter().any(is_focus_loss) {
            events.retain(|event| !erases_chosen(event));
        }
        events.append(&mut input.events);
        let held = context.input(|input| input.keys_down.iter().copied().collect());
        let click_reach = context.options(|options| options.input_options.max_click_dist);
        let turn = Turn::of(&events, held, self.has_just_chosen, click_reach);
        self.waiting = events.split_off(turn.length);
        forget_erasing_left_behind(&mut self.waiting);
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
#[path = "keys_in_turn_clicks_tests.rs"]
mod clicks_tests;
#[cfg(test)]
#[path = "keys_in_turn_tests.rs"]
mod tests;
