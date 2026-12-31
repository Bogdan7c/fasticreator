//! Что рука успела сделать за кадр и какое событие указателя должно ждать следующего.
//!
//! egui судит всё пришедшее за кадр по последнему месту указателя: кому достался щелчок и кого потащили. А протяжку, кнопку которой
//! в том же кадре отпустили, он не видит вовсе. Поэтому части одного движения руки расходятся по кадрам.
use egui::{Event, Pos2, TouchPhase};

/// Кнопка между кадрами.
#[derive(Clone, Copy, Default)]
pub(super) struct Hand {
    /// Где нажали. `None` — кнопка отпущена.
    pressed_at: Option<Pos2>,
    /// Протяжку окно уже видело в одном из прошлых кадров.
    is_drag_shown: bool,
}

/// Кадр глазами руки: что из пришедшего он уже взял.
pub(super) struct Pass {
    hand: Hand,
    /// Насколько указатель может отойти и остаться в том же месте; это мера самого egui.
    reach: f32,
    /// Кнопку нажали в этом кадре.
    is_fresh_press: bool,
    /// В этом кадре указатель ушёл от нажатия дальше щелчка.
    is_pulled: bool,
    /// Где в этом кадре отпустили кнопку.
    released_at: Option<Pos2>,
    /// В этом кадре уже набирали.
    has_typed: bool,
}

impl Pass {
    pub(super) fn new(hand: Hand, reach: f32) -> Self {
        Self {
            hand,
            reach,
            is_fresh_press: false,
            is_pulled: false,
            released_at: None,
            has_typed: false,
        }
    }

    /// Должно ли первое событие из `rest` ждать следующего кадра.
    pub(super) fn must_wait(&self, rest: &[Event]) -> bool {
        let Some(event) = rest.first() else {
            return false;
        };
        self.would_move_the_click(rest)
            || self.would_type_before_the_click(event)
            || self.would_click_after_typing(event)
            || self.would_move_the_drag(rest)
            || self.would_hide_the_drag(event)
    }

    /// Событие досталось этому кадру.
    pub(super) fn take(&mut self, event: &Event) {
        self.has_typed |= is_typing(event);
        match event {
            Event::PointerButton {
                pos, pressed: true, ..
            } => {
                self.hand = Hand {
                    pressed_at: Some(*pos),
                    is_drag_shown: false,
                };
                self.is_fresh_press = true;
                self.is_pulled = false;
            }
            Event::PointerButton {
                pos,
                pressed: false,
                ..
            } => {
                self.hand = Hand::default();
                self.is_fresh_press = false;
                self.is_pulled = false;
                self.released_at = Some(*pos);
            }
            moved => self.is_pulled |= self.pulls(moved),
        }
    }

    /// Рука после этого кадра.
    pub(super) fn end(self) -> Hand {
        Hand {
            is_drag_shown: self.hand.is_drag_shown || self.is_pulled,
            ..self.hand
        }
    }

    /// Уводит ли событие указатель от щелчка этого кадра: тогда щелчок разбирают без него.
    fn would_move_the_click(&self, rest: &[Event]) -> bool {
        let Some(click) = self.released_at else {
            return false;
        };
        match rest.first() {
            Some(Event::PointerButton { pos, .. }) => click.distance(*pos) > self.reach,
            // Движение, даже малое, может быть уже над соседней целью. Не рвут только дрожь перед следующим щелчком двойного.
            Some(Event::PointerMoved(pos) | Event::Touch { pos, .. }) => {
                *pos != click
                    && (click.distance(*pos) > self.reach || !self.presses_again(rest, click))
            }
            _ => false,
        }
    }

    /// Нажимают ли после движения снова там же.
    fn presses_again(&self, rest: &[Event], click: Pos2) -> bool {
        let next = rest.iter().find(|event| !is_only_pointing(event));
        matches!(
            next,
            Some(Event::PointerButton { pos, pressed: true, .. }) if click.distance(*pos) <= self.reach
        )
    }

    /// Набранное после щелчка: щелчок мог открыть поле, и буквы должны достаться ему, а не сочетаниям окна.
    fn would_type_before_the_click(&self, event: &Event) -> bool {
        self.released_at.is_some() && is_typing(event)
    }

    /// Щелчок после набранного: поле под ним забрало бы клавиатуру раньше, чем то, где набирали, увидит набранное, — нарисованное выше берёт фокус первым.
    fn would_click_after_typing(&self, event: &Event) -> bool {
        self.has_typed && matches!(event, Event::PointerButton { .. })
    }

    /// Нажали и сразу повели: тащить должны то, на чём нажали. Ждёт уже первый шаг, хоть он и в пределах щелчка: egui выбирает цель по последнему месту указателя, а у
    /// границы соседних целей трёх точек довольно.
    fn would_move_the_drag(&self, rest: &[Event]) -> bool {
        let (true, Some(pressed_at)) = (self.is_fresh_press, self.hand.pressed_at) else {
            return false;
        };
        let moved = rest.first().and_then(moved_to);
        moved.is_some_and(|pos| pos != pressed_at) && !self.is_only_a_click(rest, pressed_at)
    }

    /// Дрожь щелчка: кнопку отпускают тут же, и дальше щелчка указатель до того не уходил. Такое не рвут: долгий кадр посередине сделал бы из щелчка удержание.
    fn is_only_a_click(&self, rest: &[Event], pressed_at: Pos2) -> bool {
        let is_near = |pos: Pos2| pressed_at.distance(pos) <= self.reach;
        for event in rest {
            match event {
                Event::PointerButton {
                    pos,
                    pressed: false,
                    ..
                } => return is_near(*pos),
                pointing if is_only_pointing(pointing) => {
                    if moved_to(pointing).is_some_and(|pos| !is_near(pos)) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        false
    }

    /// Повели и тут же отпустили, а окно протяжки ещё не видело.
    fn would_hide_the_drag(&self, event: &Event) -> bool {
        let is_release = matches!(event, Event::PointerButton { pressed: false, .. });
        is_release && self.is_pulled && !self.hand.is_drag_shown
    }

    /// Движение с нажатой кнопкой дальше щелчка.
    fn pulls(&self, event: &Event) -> bool {
        let pressed_at = self.hand.pressed_at;
        moved_to(event)
            .zip(pressed_at)
            .is_some_and(|(pos, pressed)| pressed.distance(pos) > self.reach)
    }
}

/// Куда событие увело указатель или палец.
fn moved_to(event: &Event) -> Option<Pos2> {
    match event {
        Event::PointerMoved(pos)
        | Event::Touch {
            pos,
            phase: TouchPhase::Move,
            ..
        } => Some(*pos),
        _ => None,
    }
}

/// Набирает: клавишей, буквами, из буфера или методом ввода.
fn is_typing(event: &Event) -> bool {
    matches!(
        event,
        Event::Key { pressed: true, .. }
            | Event::Text(_)
            | Event::Paste(_)
            | Event::Copy
            | Event::Cut
            | Event::Ime(_)
    )
}

/// Только показывает, где указатель: ничего не нажимает и не набирает.
fn is_only_pointing(event: &Event) -> bool {
    matches!(
        event,
        Event::PointerMoved(_) | Event::MouseMoved(_) | Event::Touch { .. } | Event::PointerGone
    )
}
