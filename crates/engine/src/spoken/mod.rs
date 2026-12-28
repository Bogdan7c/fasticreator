//! Речь монтажа: фразы и слова на своих местах и правила, по которым из неё вырезают паузы.
//!
//! Что услышано, знает движок, а решают по этому субтитры, настройки и панели. Поэтому здесь только
//! значения и чистый расчёт: ни движка, ни окна, ни файла настроек модуль не знает.
pub mod gaps;

use crate::model::{
    ids::MediaId,
    project::CutPlace,
    time::{Time, TimeRange},
};
use std::ops::Range;

/// Фраза на своём месте в монтаже.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptLine {
    pub start: Time,
    pub end: Time,
    pub text: String,
    /// Модель гадала: текст стоит проверить.
    pub is_doubtful: bool,
    /// Слова в порядке текста. Пусто, пока их места не найдены.
    pub words: Vec<TranscriptWord>,
    /// Звучащие запинки, которых в тексте нет: «эээ», «ммм».
    pub hums: Vec<TimeRange>,
    pub run: RunId,
}

/// Непрерывный кусок монтажа: материал в нём идёт по порядку, пусть и с вырезанным. Молчание
/// внутри него — пауза в речи, а между разными кусками стоит уже что-то другое.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunId(pub u32);

/// Место, откуда из материала что-то вырезано.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seam {
    pub at: Time,
    /// Всё, чего здесь не хватает.
    pub missing: CutPlace,
}

/// Вся речь монтажа.
#[derive(Debug, Clone, Default)]
pub struct SpokenText {
    pub lines: Vec<TranscriptLine>,
    pub seams: Vec<Seam>,
}

/// Слово фразы на своём месте в монтаже.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptWord {
    pub start: Time,
    pub end: Time,
    /// Какие байты текста фразы оно занимает, вместе со знаками препинания.
    pub text: Range<usize>,
    pub said: SaidAt,
    /// Слово вырезано: здесь его можно вернуть. На монтаже оно стоит на шве и длины не имеет.
    pub cut: Option<CutPlace>,
}

/// Где в файле звучит слово.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SaidAt {
    pub media: MediaId,
    pub start: Time,
    pub end: Time,
}

/// Слово, каким его узнают и после правок: место в файле и на монтаже.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WordKey {
    said: SaidAt,
    /// Один и тот же кусок файла бывает на монтаже не раз.
    start: Time,
}

impl WordKey {
    pub const fn of(word: &TranscriptWord) -> Self {
        Self {
            said: word.said,
            start: word.start,
        }
    }
}

impl TranscriptLine {
    /// Байты слова, которое звучит в момент `at`. В паузе звучащим считается последнее сказанное.
    pub fn word_at(&self, at: Time) -> Option<Range<usize>> {
        let mut words = self.words.iter().rev();
        let spoken = words.find(|word| word.cut.is_none() && word.start <= at)?;
        Some(spoken.text.clone())
    }

    /// Вырезана ли фраза целиком.
    pub fn is_cut(&self) -> bool {
        !self.words.is_empty() && self.words.iter().all(|word| word.cut.is_some())
    }

    /// Фраза без вырезанных слов: то, что услышит зритель. `None` — не услышит ничего.
    pub fn heard(&self) -> Option<Self> {
        if self.words.iter().all(|word| word.cut.is_none()) {
            return Some(self.clone());
        }
        if self.is_cut() {
            return None;
        }
        let mut heard = Self {
            text: String::with_capacity(self.text.len()),
            words: Vec::with_capacity(self.words.len()),
            hums: self.hums.clone(),
            ..*self
        };
        // Место, до которого текст уже разобран.
        let mut copied = 0;
        for (index, word) in self.words.iter().enumerate() {
            let before = self.text.get(copied..word.text.start).unwrap_or_default();
            heard.text.push_str(before);
            if word.cut.is_some() {
                // Вместе со словом уходит и пробел за ним.
                let next = self.words.get(index + 1);
                copied = next.map_or(self.text.len(), |next| next.text.start);
                continue;
            }
            let start = heard.text.len();
            heard.text.push_str(&self.text[word.text.clone()]);
            heard.words.push(TranscriptWord {
                text: start..heard.text.len(),
                ..word.clone()
            });
            copied = word.text.end;
        }
        heard.text.truncate(heard.text.trim_end().len());
        Some(heard)
    }
}
