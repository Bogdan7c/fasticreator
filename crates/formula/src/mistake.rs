//! Ошибка в тексте формулы: место и слова для человека.
use std::{fmt, ops::Range};

/// Почему формула не годится. Показывается под полем, поэтому написана по-английски, как всё окно.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistake {
    /// Байты текста, которые надо подчеркнуть.
    pub at: Range<usize>,
    pub text: String,
    pub kind: MistakeKind,
}

/// Чем окну отличать одну ошибку от другой: слова для этого не годятся.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MistakeKind {
    /// Такого имени нет, и на известные формуле слова оно не похоже. Хозяин ручек может знать больше.
    UnknownName,
    Other,
}

impl Mistake {
    pub fn new(at: Range<usize>, text: impl Into<String>) -> Self {
        Self {
            at,
            text: text.into(),
            kind: MistakeKind::Other,
        }
    }
}

impl fmt::Display for Mistake {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

impl std::error::Error for Mistake {}

/// Самое похожее слово из `known`, если человек, судя по всему, просто опечатался.
pub fn similar<'a>(typed: &str, known: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let letters = |word: &str| word.to_lowercase().chars().collect::<Vec<_>>();
    let typed = letters(typed);
    let distances = known.map(|word| (distance(&typed, &letters(word)), word));
    let (steps, word) = distances.min_by_key(|(steps, _)| *steps)?;
    // Ошиблись не больше чем в двух буквах из пяти: иначе совет сбивает с толку.
    (steps * 5 <= typed.len() * 2).then_some(word)
}

/// Сколько букв надо вставить, убрать или заменить, чтобы из одного слова вышло другое.
fn distance(one: &[char], other: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=other.len()).collect();
    for (line, letter) in one.iter().enumerate() {
        let mut corner = row[0];
        row[0] = line + 1;
        for (column, wanted) in other.iter().enumerate() {
            let replaced = corner + usize::from(letter != wanted);
            corner = row[column + 1];
            row[column + 1] = replaced.min(corner + 1).min(row[column] + 1);
        }
    }
    row[other.len()]
}
