//! Клавиши набора: что просит событие окна и какой правкой текста это становится.
use crate::model::text::{TextEdit, TextRange};
use egui::{Event, ImeEvent, Key, Modifiers};
use lettering::{CaretStep, Erase, LetterSelection, Reach, Typeset};

/// Что попросили сделать с текстом.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Intent {
    Step(CaretStep, Reach),
    SelectAll,
    Insert(String),
    Erase(Erase),
    /// Метод ввода показывает слово, которое ещё не принято.
    Compose(String),
    /// Метод ввода просит стереть буквы вокруг курсора.
    EraseAround {
        before: usize,
        after: usize,
    },
    Copy,
    Cut,
    Undo,
    Redo,
    /// Закончить набор.
    Leave,
}

impl Intent {
    /// `composing` — выделено не принятое слово метода ввода.
    pub(super) fn of(event: &Event, composing: bool) -> Option<Self> {
        match event {
            Event::Text(text) => typed(text),
            Event::Paste(text) => (!text.is_empty()).then(|| Self::Insert(text.clone())),
            Event::Copy => Some(Self::Copy),
            Event::Cut => Some(Self::Cut),
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => pressed(*key, *modifiers),
            Event::Ime(event) => input_method(event, composing),
            _ => None,
        }
    }
}

/// Перевод строки приходит ещё и клавишей: её и слушаем, иначе строк стало бы две.
fn typed(text: &str) -> Option<Intent> {
    let is_letters = !text.is_empty() && !matches!(text, "\n" | "\r");
    is_letters.then(|| Intent::Insert(text.to_owned()))
}

fn pressed(key: Key, modifiers: Modifiers) -> Option<Intent> {
    let by_word = modifiers.ctrl || modifiers.alt;
    let reach = if modifiers.shift {
        Reach::Extend
    } else {
        Reach::Move
    };
    let step = |letter, word| Some(Intent::Step(if by_word { word } else { letter }, reach));
    let erase = |letter, word| Some(Intent::Erase(if by_word { word } else { letter }));
    match key {
        Key::ArrowLeft => step(CaretStep::Left, CaretStep::WordLeft),
        Key::ArrowRight => step(CaretStep::Right, CaretStep::WordRight),
        Key::ArrowUp => step(CaretStep::Up, CaretStep::TextStart),
        Key::ArrowDown => step(CaretStep::Down, CaretStep::TextEnd),
        Key::Home => step(CaretStep::LineStart, CaretStep::TextStart),
        Key::End => step(CaretStep::LineEnd, CaretStep::TextEnd),
        Key::Backspace => erase(Erase::LetterBefore, Erase::WordBefore),
        Key::Delete => erase(Erase::LetterAfter, Erase::WordAfter),
        Key::Enter => Some(Intent::Insert("\n".to_owned())),
        Key::Escape => Some(Intent::Leave),
        Key::A if modifiers.command => Some(Intent::SelectAll),
        Key::Z if modifiers.command && modifiers.shift => Some(Intent::Redo),
        Key::Y if modifiers.command => Some(Intent::Redo),
        Key::Z if modifiers.command => Some(Intent::Undo),
        _ => None,
    }
}

fn input_method(event: &ImeEvent, composing: bool) -> Option<Intent> {
    match event {
        // Пустые события приходят и без набора слова: они стёрли бы выделенное.
        ImeEvent::Preedit { text, .. } | ImeEvent::Commit(text)
            if text.is_empty() && !composing =>
        {
            None
        }
        ImeEvent::Preedit { text, .. } => Some(Intent::Compose(text.clone())),
        ImeEvent::Commit(text) => Some(Intent::Insert(text.clone())),
        ImeEvent::DeleteSurrounding {
            before_chars,
            after_chars,
        } => Some(Intent::EraseAround {
            before: *before_chars,
            after: *after_chars,
        }),
        #[expect(deprecated)]
        ImeEvent::Enabled | ImeEvent::Disabled => None,
    }
}

/// Замена выделенного или места курсора на `with`.
pub(super) fn replace(range: TextRange, with: String) -> Option<TextEdit> {
    (!range.is_empty() || !with.is_empty()).then_some(TextEdit::Replace { range, with })
}

/// Байты вокруг выделения, которые просит стереть метод ввода: счёт идёт знаками.
pub(super) fn around(
    text: &str,
    selection: LetterSelection,
    before: usize,
    after: usize,
) -> TextRange {
    let range = selection.range();
    let head = text.get(..range.start).unwrap_or_default();
    let tail = text.get(range.end..).unwrap_or_default();
    let start = match before.checked_sub(1) {
        Some(skipped) => head
            .char_indices()
            .rev()
            .nth(skipped)
            .map_or(0, |(at, _)| at),
        None => range.start,
    };
    let end = tail
        .char_indices()
        .nth(after)
        .map_or(text.len(), |(at, _)| range.end + at);
    start..end
}

/// Выделение после движения курсора; `None` — просили не движение.
pub(super) fn moved(
    set: &Typeset,
    from: LetterSelection,
    text: &str,
    intent: &Intent,
) -> Option<LetterSelection> {
    match intent {
        Intent::Step(step, reach) => Some(set.step(from, *step, *reach)),
        Intent::SelectAll => Some(set.select(0..text.len())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, modifiers: Modifiers) -> Option<Intent> {
        let event = Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        Intent::of(&event, false)
    }

    #[test]
    fn enter_makes_one_new_line_and_a_space_one_space() {
        assert_eq!(Intent::of(&Event::Text("\n".into()), false), None);
        let line = Some(Intent::Insert("\n".into()));
        assert_eq!(key(Key::Enter, Modifiers::NONE), line);
        assert_eq!(key(Key::Space, Modifiers::NONE), None);
        let space = Some(Intent::Insert(" ".into()));
        assert_eq!(Intent::of(&Event::Text(" ".into()), false), space);
    }

    #[test]
    fn modifiers_choose_words_and_selection() {
        let step = |step, reach| Some(Intent::Step(step, reach));
        let shift_ctrl = Modifiers::CTRL | Modifiers::SHIFT;
        assert_eq!(
            key(Key::ArrowLeft, shift_ctrl),
            step(CaretStep::WordLeft, Reach::Extend)
        );
        assert_eq!(
            key(Key::Home, Modifiers::NONE),
            step(CaretStep::LineStart, Reach::Move)
        );
        let command = Modifiers::COMMAND;
        assert_eq!(key(Key::Z, command), Some(Intent::Undo));
        assert_eq!(key(Key::Z, command | Modifiers::SHIFT), Some(Intent::Redo));
        // Команды монтажа во время набора молчат.
        assert_eq!(key(Key::B, command), None);
    }

    #[test]
    fn an_idle_input_method_does_not_erase_the_selection() {
        let preedit = |text: &str| {
            Event::Ime(ImeEvent::Preedit {
                text: text.to_owned(),
                active_range_chars: None,
            })
        };
        assert_eq!(Intent::of(&preedit(""), false), None);
        assert_eq!(
            Intent::of(&preedit(""), true),
            Some(Intent::Compose(String::new()))
        );
        let word = Some(Intent::Compose("かな".into()));
        assert_eq!(Intent::of(&preedit("かな"), false), word);
    }

    #[test]
    fn letters_around_the_caret_are_counted_by_characters() {
        let set = lettering::Fonts::shared().typeset(&lettering::TextBlock {
            text: "Раз два".into(),
            style: lettering::LetterStyle {
                family: lettering::DEFAULT_FAMILY.into(),
                weight: 400,
                italic: false,
                size: 40.0,
                spacing: 0.0,
            },
            parts: Vec::new(),
            alignment: lettering::Alignment::Left,
            line_spacing: 1.0,
            room: lettering::Room::Wrap(900.0),
            digits: Default::default(),
        });
        let caret = set.caret_before(7);
        assert_eq!(around("Раз два", caret, 2, 1), 4..9);
        assert_eq!(around("Раз два", caret, 0, 0), 7..7);
        assert_eq!(around("Раз два", caret, 90, 90), 0..13);
    }
}
