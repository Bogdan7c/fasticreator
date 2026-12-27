//! Вопрос о цвете под указателем: каким его видит инструмент, до которого очередь ещё не дошла.
//!
//! Просмотр спрашивает, видеокарта отвечает через кадр-другой. Одинаково спрашивают и рука,
//! которая правит цвет, и маска по цвету.
use crate::engine::ToolInput;

/// Цвет места, каким его видит инструмент.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picked {
    /// Доли сторон кадра.
    pub at: [f32; 2],
    /// Сигнал экрана.
    pub color: [f32; 3],
}

#[derive(Debug, Clone, Default)]
pub struct ColorEye {
    /// Каким показать кадр, чтобы узнать цвет на входе инструмента.
    input: Option<ToolInput>,
    /// Место, о цвете которого спрашивают.
    asked: Option<[f32; 2]>,
    picked: Option<Picked>,
}

impl ColorEye {
    /// О каком месте спрашивать дальше. `None` — указатель вне кадра.
    pub const fn ask(&mut self, at: Option<[f32; 2]>) {
        self.asked = at;
    }

    pub const fn asked(&self) -> Option<[f32; 2]> {
        self.asked
    }

    /// Ответ видеокарты.
    pub const fn answer(&mut self, picked: Option<Picked>) {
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
    use crate::test_support::DirectIds;
    use crate::{engine::Unapplied, model::ids::IdAllocator};
    use property::Id;

    #[test]
    fn a_colour_seen_by_another_tool_is_forgotten() {
        let clip = IdAllocator::default().clip();
        let input = |not_yet_applied| ToolInput {
            clip,
            effect: None,
            not_yet_applied,
            layers_above: Vec::new(),
        };
        let mut eye = ColorEye::default();
        assert!(eye.look_through(input(Unapplied::WholeEffect)));
        let picked = Picked {
            at: [0.5; 2],
            color: [0.2; 3],
        };
        eye.answer(Some(picked));
        assert!(!eye.look_through(input(Unapplied::WholeEffect)));
        assert_eq!(eye.picked(), Some(picked));
        let warper = Unapplied::Knobs(vec![Id::new("warper").unwrap()]);
        assert!(eye.look_through(input(warper)));
        assert_eq!(eye.picked(), None);
    }
}
