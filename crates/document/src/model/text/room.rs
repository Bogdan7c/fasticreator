//! Место титра: самая длинная строка и что делать с текстом, который в неё не влез.

use super::{TextAlignment, TextStyle};
use crate::model::{inherit::inherits, pivot::PivotSpot};

/// Что происходит со строкой длиннее [`TextRoom::longest`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Overflow {
    /// Строка переносится.
    #[default]
    Wrap,
    /// Буквы ужимаются до предела, и только потом строка переносится.
    Shrink,
    /// Ничего: строка идёт дальше, хоть за край кадра.
    Free,
}

essence::essence! {
    enum Overflow { Wrap, Shrink, Free }
}

/// Место для строк титра.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextRoom {
    /// Самая длинная строка, проценты ширины кадра.
    pub longest: f32,
    pub overflow: Overflow,
    /// Меньше этой части своего размера буквы не ужимаются, проценты.
    pub smallest: f32,
    /// В сколько строк ужимать каждый абзац.
    pub most_lines: f32,
    /// Точка, которая стоит на месте, когда текст меняет размер. `None` — её подсказывает выравнивание.
    pub hold: Option<PivotSpot>,
}

essence::essence! {
    struct TextRoom { longest, overflow, smallest, most_lines, hold }
}

inherits!(TextRoom { longest, overflow, smallest, most_lines, hold; });

impl Default for TextRoom {
    fn default() -> Self {
        Self {
            longest: 90.0,
            overflow: Overflow::default(),
            smallest: 60.0,
            most_lines: 1.0,
            hold: None,
        }
    }
}

impl TextStyle {
    /// За какую точку держится текст. Строки, выровненные влево, растут вправо, и наоборот.
    pub fn held_spot(&self) -> PivotSpot {
        self.room.hold.unwrap_or(match self.format.alignment {
            TextAlignment::Left => PivotSpot::LEFT,
            TextAlignment::Center => PivotSpot::CENTER,
            TextAlignment::Right => PivotSpot::RIGHT,
        })
    }
}
