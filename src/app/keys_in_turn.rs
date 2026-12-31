//! Стирающая клавиша и щелчок в новом месте читаются в свой черёд.
//!
//! Медленный кадр приносит несколько нажатий разом, а окно разбирает их не в порядке прихода: Escape раньше сочетаний, сочетания раньше
//! щелчков по панелям, а сами сочетания в порядке своей таблицы. Щёлкнули по метке и нажали Delete — стирался клип, выбранный до метки.
//! Поэтому Delete и Cut получают кадр, в котором кроме них никто ничего не выбирает, и приходят после кадра, в котором выбранное к ним
//! успели нарисовать. Нажатое позже ждёт вместе с ними, и порядок нажатий не меняется.
//!
//! Со щелчками и протяжками то же: egui за кадр смотрит на одно место указателя, последнее. Что из движения руки ждёт следующего
//! кадра, решает [`pointer`].
//!
//! Крючок ввода egui — единственное место, где это можно сделать: щелчки egui разбирает до того, как окно получает слово.
use crate::ui::editor_request::erases_chosen;
use egui::{Context, Event, Key, RawInput};
use pointer::{Hand, Pass};
use std::collections::HashSet;

mod pointer;

/// Дольше этого кадры с ждущим нажатием не расходятся: следующий кадр окно просит сразу, и раз его так долго не было, оно не
/// рисовалось (свёрнуто, спрятано, погашен экран). Не настройка: это предел, за которым стирать по старому нажатию опасно.
const STALL_SECONDS: f64 = 2.0;

#[derive(Default)]
struct KeysInTurn {
    /// Нажатия, которые ждут следующего кадра, в порядке прихода.
    waiting: Vec<Event>,
    /// В прошлом кадре могли что-то выбрать: нарисуют это только в следующем.
    has_just_chosen: bool,
    /// Кнопка мыши, как её оставил прошлый кадр.
    hand: Hand,
    /// Когда был прошлый кадр, по часам окна.
    passed_at: Option<f64>,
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
    /// Кнопка мыши после них.
    hand: Hand,
}

impl Turn {
    /// `held` — клавиши, которые уже держат: повтор удерживаемой egui отмечает позже нас.
    fn of(
        events: &[Event],
        mut held: HashSet<Key>,
        has_just_chosen: bool,
        mut pointer: Pass,
    ) -> Self {
        let mut chooses = false;
        // Стирающее нажатие этого кадра.
        let mut erased: Option<&Event> = None;
        let mut length = 0;
        for event in events {
            if pointer.must_wait(&events[length..]) {
                break;
            }
            match weight(event, &mut held) {
                // Удерживаемое Ctrl+X оконная система присылает одним «вырезать» за другим, без клавиши. Следом идущее — повтор.
                Weight::Erases if matches!((erased, event), (Some(Event::Cut), Event::Cut)) => {}
                Weight::Erases if has_just_chosen || chooses || erased.is_some() => break,
                Weight::Erases => erased = Some(event),
                Weight::Chooses if erased.is_some() => break,
                Weight::Chooses => chooses = true,
                Weight::Passes => {}
            }
            pointer.take(event);
            length += 1;
        }
        Self {
            length,
            chooses,
            hand: pointer.end(),
        }
    }
}

/// Долго ли не было кадров между прошлым и этим.
fn has_stalled(before: Option<f64>, now: Option<f64>) -> bool {
    matches!((before, now), (Some(before), Some(now)) if now - before > STALL_SECONDS)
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
        // Ждавшее к уходу фокуса или к долгой паузе без кадров не исполняют, даже если его черёд как раз подошёл.
        if input.events.iter().any(is_focus_loss) || has_stalled(self.passed_at, input.time) {
            events.retain(|event| !erases_chosen(event));
        }
        self.passed_at = input.time;
        events.append(&mut input.events);
        let held = context.input(|input| input.keys_down.iter().copied().collect());
        let click_reach = context.options(|options| options.input_options.max_click_dist);
        let pointer = Pass::new(self.hand, click_reach);
        let turn = Turn::of(&events, held, self.has_just_chosen, pointer);
        self.hand = turn.hand;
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
    // Щелчки считают там же, где делят по кадрам: счёт опирается на то, что в одном кадре щёлкают по одному месту.
    crate::widgets::clicks::install(context);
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
