//! Курсор и выделение в набранном тексте: по ним текст печатают прямо в кадре.
//!
//! Места считает тот же набор, что рисует буквы, поэтому курсор всегда стоит у своей буквы.
use crate::{Rect, Typeset};
use parley::{
    BoundingBox,
    editing::{Cursor, Selection},
    layout::Affinity,
};
use std::ops::Range;

/// Курсор вместе с выделением. Помнит столбец, к которому возвращаются стрелки вверх и вниз.
#[derive(Clone, Copy, Debug, Default)]
pub struct LetterSelection(Selection);

/// Куда идёт курсор.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaretStep {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    TextStart,
    TextEnd,
}

/// Что делает движение курсора с выделением.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Снимает его.
    Move,
    /// Растягивает.
    Extend,
}

/// Что выделяет нажатие.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Ничего: только ставит курсор.
    Place,
    Word,
    Line,
}

/// Что стирает клавиша, когда ничего не выделено.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erase {
    LetterBefore,
    LetterAfter,
    WordBefore,
    WordAfter,
}

impl LetterSelection {
    /// Выделенные байты строки; у простого курсора отрезок пуст.
    pub fn range(&self) -> Range<usize> {
        self.0.text_range()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_collapsed()
    }

    /// Байт, перед которым стоит курсор.
    pub fn caret(&self) -> usize {
        self.0.focus().index()
    }

    /// Курсор на том же месте без выделения.
    pub fn collapsed(&self) -> Self {
        Self(self.0.collapse())
    }
}

impl Typeset {
    /// Курсор перед байтом `at`. Место за концом текста становится концом.
    pub fn caret_before(&self, at: usize) -> LetterSelection {
        LetterSelection(Cursor::from_byte_index(&self.layout, at, Affinity::Downstream).into())
    }

    /// Выделяет байты `range`; курсор — в конце.
    pub fn select(&self, range: Range<usize>) -> LetterSelection {
        let place = |at| Cursor::from_byte_index(&self.layout, at, Affinity::Downstream);
        LetterSelection(Selection::new(place(range.start), place(range.end)))
    }

    /// То же выделение после перемены набора: шрифта, размера или самого текста.
    pub fn renew(&self, selection: LetterSelection) -> LetterSelection {
        LetterSelection(selection.0.refresh(&self.layout))
    }

    /// Выделение после нажатия в точке набора.
    pub fn pick(&self, x: f32, y: f32, pick: Pick) -> LetterSelection {
        LetterSelection(match pick {
            Pick::Place => Selection::from_point(&self.layout, x, y),
            Pick::Word => Selection::word_from_point(&self.layout, x, y),
            Pick::Line => Selection::hard_line_from_point(&self.layout, x, y),
        })
    }

    /// Выделение, растянутое до точки набора. После выбора слова растёт словами.
    pub fn stretch(&self, selection: LetterSelection, x: f32, y: f32) -> LetterSelection {
        LetterSelection(selection.0.extend_to_point(&self.layout, x, y))
    }

    pub fn step(&self, from: LetterSelection, step: CaretStep, reach: Reach) -> LetterSelection {
        let (selection, layout) = (from.0, &self.layout);
        let extend = reach == Reach::Extend;
        LetterSelection(match step {
            CaretStep::Left => selection.previous_visual(layout, extend),
            CaretStep::Right => selection.next_visual(layout, extend),
            CaretStep::WordLeft => selection.previous_visual_word(layout, extend),
            CaretStep::WordRight => selection.next_visual_word(layout, extend),
            CaretStep::Up => selection.previous_line(layout, extend),
            CaretStep::Down => selection.next_line(layout, extend),
            CaretStep::LineStart => selection.line_start(layout, extend),
            CaretStep::LineEnd => selection.line_end(layout, extend),
            CaretStep::TextStart => selection.move_lines(layout, isize::MIN, extend),
            CaretStep::TextEnd => selection.move_lines(layout, isize::MAX, extend),
        })
    }

    /// Байты, которые сотрёт клавиша. Выделенное стирается целиком, что бы ни просили.
    pub fn erased(&self, selection: LetterSelection, erase: Erase) -> Range<usize> {
        if !selection.is_empty() {
            return selection.range();
        }
        let focus = selection.0.focus();
        let at = focus.index();
        let [before, after] = focus.logical_clusters(&self.layout);
        match erase {
            Erase::LetterBefore => before.map_or(at..at, |letter| letter.text_range()),
            Erase::LetterAfter => after.map_or(at..at, |letter| letter.text_range()),
            Erase::WordBefore => focus.previous_logical_word(&self.layout).index()..at,
            Erase::WordAfter => at..focus.next_logical_word(&self.layout).index(),
        }
    }

    /// Место курсора шириной `width`.
    pub fn caret_place(&self, selection: LetterSelection, width: f32) -> Rect {
        rect(selection.0.focus().geometry(&self.layout, width))
    }

    /// Закрашенные места выделения: по одному и больше на строку.
    pub fn selected_places(&self, selection: LetterSelection) -> Vec<Rect> {
        let places = selection.0.geometry(&self.layout);
        places.into_iter().map(|(place, _)| rect(place)).collect()
    }
}

fn rect(bounds: BoundingBox) -> Rect {
    Rect {
        left: bounds.x0 as f32,
        top: bounds.y0 as f32,
        right: bounds.x1 as f32,
        bottom: bounds.y1 as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Alignment, DEFAULT_FAMILY, Fonts, LetterStyle, Room, TextBlock};

    fn set(text: &str) -> Typeset {
        Fonts::new().typeset(&TextBlock {
            text: text.to_owned(),
            style: LetterStyle {
                family: DEFAULT_FAMILY.to_owned(),
                weight: 400,
                italic: false,
                size: 40.0,
                spacing: 0.0,
            },
            parts: Vec::new(),
            alignment: Alignment::Center,
            line_spacing: 1.0,
            room: Room::Wrap(400.0),
            digits: crate::Digits::AsDrawn,
        })
    }

    #[test]
    fn empty_text_still_has_a_place_for_the_caret() {
        let set = set("");
        assert!(set.glyphs.is_empty() && set.bounds().is_none());
        let caret = set.caret_place(set.caret_before(0), 2.0);
        assert!(caret.height() > 20.0);
        assert!((caret.left - 200.0).abs() < 2.0, "{caret:?}");
        for step in [CaretStep::Left, CaretStep::Down, CaretStep::TextEnd] {
            let moved = set.step(set.caret_before(0), step, Reach::Move);
            assert_eq!(moved.caret(), 0, "{step:?}");
        }
        assert_eq!(set.erased(set.caret_before(0), Erase::LetterBefore), 0..0);
    }

    #[test]
    fn a_click_finds_the_place_between_letters() {
        let set = set("AB");
        let middle = set.lines[0].baseline - 10.0;
        let at = |x| set.pick(x, middle, Pick::Place).caret();
        assert_eq!([at(0.0), at(200.0), at(400.0)], [0, 1, 2]);
        let left = |at| set.caret_place(set.caret_before(at), 1.0).left;
        assert!(left(1) > left(0));
    }

    #[test]
    fn a_word_is_picked_whole_and_a_drag_grows_it() {
        let set = set("Раз два");
        let middle = set.lines[0].baseline - 10.0;
        let word = set.pick(set.lines[0].bounds.left + 2.0, middle, Pick::Word);
        assert_eq!(word.range(), 0..6);
        let both = set.stretch(word, 400.0, middle);
        assert_eq!(both.range(), 0..13);
        assert_eq!(set.selected_places(both).len(), 1);
        assert!(set.selected_places(both.collapsed()).is_empty());
    }

    #[test]
    fn arrows_walk_letters_words_and_lines() {
        let set = set("Раз два\nтри");
        let from = |at, step| set.step(set.caret_before(at), step, Reach::Move).caret();
        assert_eq!(from(0, CaretStep::Right), 2);
        assert_eq!(from(2, CaretStep::Left), 0);
        assert_eq!(from(0, CaretStep::TextEnd), 20);
        assert_eq!(from(20, CaretStep::TextStart), 0);
        assert_eq!(from(20, CaretStep::LineStart), 14);
        assert_eq!(from(0, CaretStep::LineEnd), 13);
        assert!(from(14, CaretStep::Up) < 14);
        assert!(from(0, CaretStep::Down) >= 14);
        let grown = set.step(set.caret_before(0), CaretStep::Right, Reach::Extend);
        assert_eq!(grown.range(), 0..2);
    }

    #[test]
    fn keys_erase_whole_letters_and_words() {
        let set = set("Раз 👨‍👩‍👧 два");
        let family = "👨‍👩‍👧".len();
        let end = "Раз 👨‍👩‍👧 два".len();
        let erased = |at, erase| set.erased(set.caret_before(at), erase);
        assert_eq!(erased(2, Erase::LetterBefore), 0..2);
        assert_eq!(erased(7, Erase::LetterAfter), 7..7 + family);
        assert_eq!(erased(end, Erase::WordBefore), end - 6..end);
        assert_eq!(erased(end, Erase::LetterAfter), end..end);
        assert_eq!(erased(0, Erase::WordAfter), 0..7);
        // Выделенное стирается целиком.
        assert_eq!(set.erased(set.select(0..6), Erase::LetterAfter), 0..6);
    }

    #[test]
    fn a_shorter_text_keeps_the_caret_inside() {
        let long = set("Длинный текст");
        let short = set("Да");
        assert_eq!(short.renew(long.select(0..20)).range(), 0..4);
    }
}
