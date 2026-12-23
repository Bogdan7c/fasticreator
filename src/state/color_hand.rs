//! Рука на кадре: правка цвета прямо в просмотре.
//!
//! Здесь только состояние руки. Что меняют её движения, решает [`crate::editor::color_grip`], а
//! цвет под ней узнаёт видеокарта.
use super::color_eye::ColorEye;
use crate::editor::color_grip::{ColorGrip, NoGrip};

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
    /// Узнаёт цвет под рукой.
    pub eye: ColorEye,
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
        self.eye.ask(Some(at));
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn putting_the_hand_away_forgets_everything() {
        let mut hand = ColorHand::default();
        hand.take_out();
        hand.press([0.1; 2]);
        hand.mark_edited();
        assert_eq!(hand.eye.asked(), Some([0.1; 2]));
        assert!(hand.hold().is_some_and(|hold| hold.has_edited));
        hand.put_away();
        assert!(!hand.is_out() && hand.hold().is_none() && hand.eye.asked().is_none());
    }
}
