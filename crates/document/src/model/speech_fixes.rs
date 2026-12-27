//! Исправления распознанной речи: что на самом деле сказано в этом месте файла.
//!
//! Исправление привязано ко времени в файле, а не к номеру слова: монтаж можно резать и
//! переставлять, модель распознавания — сменить, а исправленное останется исправленным.
use super::{
    ids::MediaId,
    text::{shared_by_letters, words_of},
    time::Time,
};
use crate::model::weight::{Weight, weighs};
use std::{collections::BTreeMap, ops::Range, sync::Arc};

/// Отрезок файла и его верный текст.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechFix {
    start: Time,
    end: Time,
    text: String,
}

impl SpeechFix {
    /// `None` — отрезок пуст или исправлять не на что.
    pub fn new(start: Time, end: Time, text: &str) -> Option<Self> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let fits = !start.is_negative() && start < end && !text.is_empty();
        fits.then_some(Self { start, end, text })
    }

    pub const fn start(&self) -> Time {
        self.start
    }

    pub const fn end(&self) -> Time {
        self.end
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Звучит ли середина отрезка внутри исправленного места.
    pub fn covers(&self, start: Time, end: Time) -> bool {
        let middle = Time::from_ticks(start.ticks().midpoint(end.ticks()));
        self.start <= middle && middle < self.end
    }

    /// Слова исправления: байты текста и время. Время между ними делится по числу букв.
    pub fn words(&self) -> impl Iterator<Item = (Range<usize>, Time, Time)> {
        let words: Vec<_> = words_of(&self.text).collect();
        let length = Time::from_ticks(self.end.ticks() - self.start.ticks());
        let starts = shared_by_letters(&self.text, &words, length).into_iter();
        let starts = starts.map(|start| Time::from_ticks(self.start.ticks() + start.ticks()));
        let starts: Vec<_> = starts.collect();
        let ends = starts.clone().into_iter().skip(1).chain([self.end]);
        let times = starts.into_iter().zip(ends);
        let words = words.into_iter().zip(times);
        words.map(|(word, (start, end))| (word, start, end))
    }
}

weighs!(SpeechFix {
    heap: [text],
    lists: [],
    plain: [start, end],
    shared: [],
});

/// Все исправления проекта. Копия дешёвая: история правок хранит документ целиком.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpeechFixes(Arc<BTreeMap<MediaId, Vec<SpeechFix>>>);

impl SpeechFixes {
    /// Байты исправлений, которых у `other` нет.
    pub(crate) fn weight_apart(&self, other: &Self) -> usize {
        if Arc::ptr_eq(&self.0, &other.0) {
            0
        } else {
            self.0.heap()
        }
    }

    /// Исправления файла по порядку, без наложений.
    pub fn of(&self, media: MediaId) -> &[SpeechFix] {
        self.0.get(&media).map_or(&[], Vec::as_slice)
    }

    pub fn iter(&self) -> impl Iterator<Item = (MediaId, &SpeechFix)> {
        let files = self.0.iter();
        files.flat_map(|(media, fixes)| fixes.iter().map(|fix| (*media, fix)))
    }

    /// Те же ли это исправления; сами тексты не сравниваются.
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Записывает исправление. От прежних в этом месте остаются только слова за его краями.
    pub(crate) fn put(&mut self, media: MediaId, fix: SpeechFix) {
        let fixes = Arc::make_mut(&mut self.0).entry(media).or_default();
        let mut kept: Vec<SpeechFix> = Vec::with_capacity(fixes.len() + 1);
        for old in fixes.drain(..) {
            if old.end <= fix.start || old.start >= fix.end {
                kept.push(old);
                continue;
            }
            let outside = old
                .words()
                .filter(|(_, start, end)| !fix.covers(*start, *end));
            // Слово, которое новое исправление задело краем, уступает ему свой край.
            let outside = outside.filter_map(|(word, start, end)| {
                let (start, end) = if start < fix.start {
                    (start, end.min(fix.start))
                } else {
                    (start.max(fix.end), end)
                };
                SpeechFix::new(start, end, &old.text[word])
            });
            kept.extend(outside);
        }
        kept.push(fix);
        kept.sort_by_key(|fix| fix.start);
        *fixes = kept;
    }

    /// Файл ушёл из проекта.
    pub(crate) fn forget(&mut self, media: MediaId) {
        if self.0.contains_key(&media) {
            Arc::make_mut(&mut self.0).remove(&media);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    fn fix(start: f64, end: f64, text: &str) -> SpeechFix {
        SpeechFix::new(seconds(start), seconds(end), text).unwrap()
    }

    fn all(fixes: &SpeechFixes) -> Vec<(f64, f64, &str)> {
        let fixes = fixes.iter().map(|(_, fix)| fix);
        fixes
            .map(|fix| (fix.start.as_secs_f64(), fix.end.as_secs_f64(), fix.text()))
            .collect()
    }

    #[test]
    fn a_later_fix_replaces_only_the_words_it_covers() {
        let media = MediaId::from_value(1);
        let mut fixes = SpeechFixes::default();
        fixes.put(media, fix(4.0, 6.0, "Анна  Павлова"));
        fixes.put(media, fix(1.0, 2.0, "Здравствуйте,"));
        let untouched = fixes.clone();
        // «Анна» — четыре буквы из одиннадцати.
        let (_, _, border) = fixes.of(media)[1].words().next().unwrap();
        let surname = SpeechFix::new(border, seconds(6.0), "Петрова").unwrap();
        fixes.put(media, surname);
        let border = border.as_secs_f64();
        let expected = [
            (1.0, 2.0, "Здравствуйте,"),
            (4.0, border, "Анна"),
            (border, 6.0, "Петрова"),
        ];
        assert_eq!(all(&fixes), expected);
        assert_eq!(all(&untouched).len(), 2, "прежний документ не изменился");
        fixes.put(media, fix(3.0, 7.0, "Она"));
        assert_eq!(all(&fixes)[1..], [(3.0, 7.0, "Она")]);
        fixes.forget(media);
        assert_eq!(fixes, SpeechFixes::default());
    }

    #[test]
    fn nothing_is_not_a_fix() {
        assert_eq!(SpeechFix::new(seconds(1.0), seconds(2.0), "  "), None);
        assert_eq!(SpeechFix::new(seconds(2.0), seconds(2.0), "да"), None);
        assert_eq!(SpeechFix::new(seconds(-1.0), seconds(2.0), "да"), None);
    }
}
