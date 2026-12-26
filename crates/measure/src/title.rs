//! Титр в кадре проекта: сколько места у строк и где стоит их полоса.
//!
//! Сами буквы расставляет [`lettering`]. Здесь — всё, что ему для этого говорят: размеры в долях кадра и кегля становятся
//! пикселями проекта.
use lettering::{Alignment, LetterStyle, Room, StyledRange, TextBlock, Typeset};
use std::{borrow::Cow, ops::Range};

/// Поля по краям рамки: вплотную к краю экрана текст плохо читается.
const SAFE_MARGIN: f64 = 0.05;
/// Низ субтитра в долях высоты кадра.
const SUBTITLE_BOTTOM: f64 = 1.0 - SAFE_MARGIN * 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlignment {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextPlacement {
    /// Посреди кадра стоит эта точка текста, в долях его ширины и высоты. Она неподвижна, а текст растёт
    /// от неё.
    Held([f64; 2]),
    /// Субтитр у нижнего края рамки.
    Bottom,
}

/// Начертание. Семейства, которого нет на компьютере, не бывает ошибкой: его заменяет
/// встроенный шрифт.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFont {
    pub family: String,
    /// 400 — обычный, 700 — жирный.
    pub weight: u16,
    pub italic: bool,
}

impl Default for TextFont {
    fn default() -> Self {
        Self {
            family: lettering::DEFAULT_FAMILY.to_owned(),
            weight: 400,
            italic: false,
        }
    }
}

/// Какой ширины цифры.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Digits {
    /// Как их нарисовали в шрифте.
    #[default]
    AsDrawn,
    /// Все одинаковые: бегущее число не дрожит.
    Even,
}

/// Сколько места у строк титра. Ширины — в долях ширины кадра.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextRoom {
    /// Длинная строка переносится.
    Wrap { width: f64 },
    /// Буквы ужимаются, пока абзац не встанет в `lines` строк, но не меньше `least` от своего размера.
    Shrink {
        width: f64,
        least: f64,
        lines: usize,
    },
    /// Строка идёт, пока её не оборвёт человек.
    Free,
}

impl Default for TextRoom {
    /// Кадр без полей: вплотную к краю экрана текст плохо читается.
    fn default() -> Self {
        Self::Wrap { width: 0.9 }
    }
}

/// Что написано в титре и как стоят его строки.
#[derive(Clone, Debug, PartialEq)]
pub struct Wording<'a> {
    pub text: &'a str,
    pub font: Cow<'a, TextFont>,
    /// По порядку и не накладываются.
    pub parts: Vec<WordingPart<'a>>,
    pub alignment: TextAlignment,
    pub placement: TextPlacement,
    pub digits: Digits,
}

/// Часть текста со своим видом букв.
#[derive(Clone, Debug, PartialEq)]
pub struct WordingPart<'a> {
    /// Байты строки.
    pub range: Range<usize>,
    pub font: Cow<'a, TextFont>,
    /// Размер относительно остального текста.
    pub size_ratio: f64,
}

/// Размеры, с которыми титр набирают. Всё прочее в его виде букв с места не сдвигает.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    /// Кегль в пикселях проекта.
    pub size: f64,
    pub room: TextRoom,
    /// Добавка к промежутку между буквами, в долях кегля.
    pub letter_spacing: f64,
    /// Множитель к обычной высоте строки шрифта.
    pub line_spacing: f64,
}

impl Setting {
    fn letters(&self, font: &TextFont, ratio: f64) -> LetterStyle {
        let size = (self.size * ratio).max(1.0);
        LetterStyle {
            family: font.family.clone(),
            weight: font.weight,
            italic: font.italic,
            size: size as f32,
            spacing: (self.letter_spacing * size) as f32,
        }
    }

    /// Место для строк в кадре шириной `width`.
    fn room_within(&self, width: f64) -> Room {
        let across = |share: f64| (width * share).max(1.0) as f32;
        match self.room {
            TextRoom::Wrap { width } => Room::Wrap(across(width)),
            TextRoom::Shrink {
                width,
                least,
                lines,
            } => Room::Shrink {
                width: across(width),
                least: least as f32,
                lines,
            },
            TextRoom::Free => Room::Free,
        }
    }
}

impl Wording<'_> {
    /// Задание для набора в кадре проекта со сторонами `frame`.
    pub fn block(&self, setting: &Setting, [width, _]: [f64; 2]) -> TextBlock {
        let parts = self.parts.iter().map(|part| StyledRange {
            range: part.range.clone(),
            style: setting.letters(&part.font, part.size_ratio),
        });
        TextBlock {
            text: self.text.to_owned(),
            style: setting.letters(&self.font, 1.0),
            parts: parts.collect(),
            alignment: match self.alignment {
                TextAlignment::Left => Alignment::Left,
                TextAlignment::Center => Alignment::Center,
                TextAlignment::Right => Alignment::Right,
            },
            line_spacing: setting.line_spacing.max(0.1) as f32,
            room: setting.room_within(width),
            digits: match self.digits {
                Digits::AsDrawn => lettering::Digits::AsDrawn,
                Digits::Even => lettering::Digits::Even,
            },
        }
    }
}

impl TextPlacement {
    /// Заголовок по центру рамки.
    pub const MIDDLE: Self = Self::Held([0.5, 0.5]);

    /// Левый верхний угол полосы набора в кадре проекта со сторонами `frame`.
    pub fn origin(
        self,
        alignment: TextAlignment,
        set: &Typeset,
        [width, height]: [f64; 2],
    ) -> [f64; 2] {
        let (column, rows) = (f64::from(set.column()), f64::from(set.height()));
        match self {
            Self::Held([across, down]) => [
                width / 2.0 - held_at(across, alignment, set),
                height / 2.0 - rows * down,
            ],
            Self::Bottom => {
                let left = match alignment {
                    TextAlignment::Left => width * SAFE_MARGIN,
                    TextAlignment::Center => (width - column) / 2.0,
                    TextAlignment::Right => width * (1.0 - SAFE_MARGIN) - column,
                };
                [left, height * SUBTITLE_BOTTOM - rows]
            }
        }
    }
}

/// Где в полосе набора стоит точка строк, за которую держат титр. Держат сами строки, а не полосу:
/// иначе титр посередине кадра от одного нажатия Left улетал бы к левому краю.
fn held_at(across: f64, alignment: TextAlignment, set: &Typeset) -> f64 {
    let column = f64::from(set.column());
    match (alignment, set.bounds()) {
        // Середина строк и есть середина полосы. Строку, которая шире полосы, набор начинает от левого
        // края.
        (TextAlignment::Center, Some(bounds))
            if across == 0.5 && f64::from(bounds.width()) <= column =>
        {
            column / 2.0
        }
        (_, Some(bounds)) => f64::from(bounds.left) + f64::from(bounds.width()) * across,
        // Букв ещё нет: курсор стоит там, где появится первая.
        (TextAlignment::Left, None) => 0.0,
        (TextAlignment::Center, None) => column / 2.0,
        (TextAlignment::Right, None) => column,
    }
}

#[cfg(test)]
#[path = "title_tests.rs"]
mod tests;
