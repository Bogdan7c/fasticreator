//! Рука на кадре: правка цвета прямо в просмотре.
//!
//! Здесь только состояние руки. Что меняют её движения, решает [`crate::editor::color_grip`], а
//! цвет под ней узнаёт видеокарта.
use crate::{
    editor::color_grip::{ColorGrip, NoGrip},
    engine::ToolInput,
};

/// Цвет места, каким его видит открытый инструмент.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picked {
    /// Доли сторон кадра.
    pub at: [f32; 2],
    /// Сигнал экрана.
    pub color: [f32; 3],
}

/// Нажатие, которое ещё не отпустили.
#[derive(Debug, Clone, PartialEq)]
pub struct Hold {
    /// Место на кадре в долях его сторон.
    pub at: [f32; 2],
    /// `None` — цвет этого места ещё в пути с видеокарты.
    pub grip: Option<Result<ColorGrip, NoGrip>>,
    /// Ручки уже двигались: правка войдёт в историю одной записью.
    pub has_edited: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ColorHand {
    is_out: bool,
    hold: Option<Hold>,
    /// Каким показать кадр, чтобы узнать цвет на входе инструмента.
    input: Option<ToolInput>,
    /// Место, о цвете которого спрашивают.
    asked: Option<[f32; 2]>,
    picked: Option<Picked>,
}

impl ColorHand {
    pub const fn is_out(&self) -> bool {
        self.is_out
    }

    pub fn take_out(&mut self) {
        *self = Self {
            is_out: true,
            ..Self::default()
        };
    }

    pub fn put_away(&mut self) {
        *self = Self::default();
    }

    pub const fn hold(&self) -> Option<&Hold> {
        self.hold.as_ref()
    }

    /// Нажали на место `at`.
    pub fn press(&mut self, at: [f32; 2]) {
        self.asked = Some(at);
        self.hold = Some(Hold {
            at,
            grip: None,
            has_edited: false,
        });
    }

    /// Взялась за цвет, который пришёл с видеокарты, или не нашла, за что взяться.
    pub fn grip(&mut self, grip: Result<ColorGrip, NoGrip>) {
        if let Some(hold) = &mut self.hold {
            hold.grip = Some(grip);
        }
    }

    pub const fn mark_edited(&mut self) {
        if let Some(hold) = &mut self.hold {
            hold.has_edited = true;
        }
    }

    /// Отпустили или отменили.
    pub fn release(&mut self) {
        self.hold = None;
    }

    /// О каком месте спрашивать дальше. `None` — указатель вне кадра.
    pub fn ask(&mut self, at: Option<[f32; 2]>) {
        self.asked = at;
    }

    pub const fn asked(&self) -> Option<[f32; 2]> {
        self.asked
    }

    /// Ответ видеокарты.
    pub fn answer(&mut self, picked: Option<Picked>) {
        self.picked = picked;
    }

    pub const fn picked(&self) -> Option<Picked> {
        self.picked
    }

    /// Просит вид на входе инструмента. `true` — прежде просили другой.
    pub fn look_through(&mut self, input: ToolInput) -> bool {
        if self.input.as_ref() == Some(&input) {
            return false;
        }
        self.input = Some(input);
        // Цвет узнали глазами другого инструмента.
        self.picked = None;
        true
    }

    pub const fn input(&self) -> Option<&ToolInput> {
        self.input.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ids::IdAllocator;
    use effect_catalog::Id;

    #[test]
    fn a_colour_seen_by_another_tool_is_forgotten() {
        let clip = IdAllocator::default().clip();
        let input = |not_yet_applied| ToolInput {
            clip,
            effect: None,
            not_yet_applied,
            layers_above: Vec::new(),
        };
        let mut hand = ColorHand::default();
        hand.take_out();
        assert!(hand.look_through(input(Vec::new())));
        let picked = Picked {
            at: [0.5; 2],
            color: [0.2; 3],
        };
        hand.answer(Some(picked));
        assert!(!hand.look_through(input(Vec::new())));
        assert_eq!(hand.picked(), Some(picked));
        assert!(hand.look_through(input(vec![Id::new("warper").unwrap()])));
        assert_eq!(hand.picked(), None);
        hand.press([0.1; 2]);
        hand.mark_edited();
        assert!(hand.hold().is_some_and(|hold| hold.has_edited));
        hand.put_away();
        assert!(!hand.is_out() && hand.hold().is_none() && hand.input().is_none());
    }
}
