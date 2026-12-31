//! Выделенные слова речи и то, что с ними можно сделать.
//!
//! Слово узнают по месту в файле и на монтаже, а не по номеру в списке: пока речь ещё слушают,
//! список растёт. Слово, которого больше нет, выделенным не считается.
use crate::model::{
    ids::MediaId,
    project::CutPlace,
    settings::FrameRate,
    time::{TICKS_PER_SECOND, Time, TimeRange},
};
use crate::spoken::{TranscriptLine, TranscriptWord, WordKey};
use std::ops::Range;

/// Сколько тишины остаётся рядом с вырезанным, если она там была: края слов найдены неточно,
/// и без запаса соседнее слово лишилось бы первого звука.
const KEPT_SILENCE: i64 = TICKS_PER_SECOND / 25;
/// Молчание длиннее — уже не пауза между словами, а происходящее в кадре. Вместе со словами
/// оно не уходит.
const LONGEST_PAUSE: i64 = TICKS_PER_SECOND;

/// Слова от одного до другого, в любую сторону.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordSpan {
    /// Слово, с которого начали выделять.
    pub anchor: WordKey,
    pub head: WordKey,
}

impl WordSpan {
    pub const fn single(word: WordKey) -> Self {
        Self {
            anchor: word,
            head: word,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SpeechSelection {
    span: Option<WordSpan>,
    is_correcting: bool,
}

impl SpeechSelection {
    pub const fn span(&self) -> Option<WordSpan> {
        self.span
    }

    pub(super) const fn select(&mut self, span: WordSpan) {
        self.span = Some(span);
        self.is_correcting = false;
    }

    pub const fn clear(&mut self) {
        self.span = None;
        self.is_correcting = false;
    }

    /// Открывает поле ввода на месте выделенных слов.
    pub const fn correct(&mut self) {
        self.is_correcting = self.span.is_some();
    }

    pub const fn stop_correcting(&mut self) {
        self.is_correcting = false;
    }

    pub const fn is_correcting(&self) -> bool {
        self.is_correcting
    }

    pub fn words<'a>(&self, lines: &'a [TranscriptLine]) -> Option<SelectedWords<'a>> {
        SelectedWords::find(lines, self.span?)
    }
}

/// Место слова: номер фразы и номер слова в ней.
type WordPlace = (usize, usize);

/// Выделенные слова, найденные в нынешнем тексте.
#[derive(Debug, Clone, Copy)]
pub struct SelectedWords<'a> {
    lines: &'a [TranscriptLine],
    first: WordPlace,
    last: WordPlace,
}

/// Слова, которые можно исправить: звучат подряд в одной фразе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Correctable<'a> {
    pub text: &'a str,
    pub media: MediaId,
    pub start: Time,
    pub end: Time,
    /// Где это звучит на монтаже.
    pub heard: TimeRange,
}

impl<'a> SelectedWords<'a> {
    pub fn find(lines: &'a [TranscriptLine], span: WordSpan) -> Option<Self> {
        let place = |key: WordKey| {
            let mut lines = lines.iter().enumerate();
            lines.find_map(|(row, line)| {
                let mut words = line.words.iter();
                let word = words.position(|word| WordKey::of(word) == key)?;
                Some((row, word))
            })
        };
        let (anchor, head) = (place(span.anchor)?, place(span.head)?);
        Some(Self {
            lines,
            first: anchor.min(head),
            last: anchor.max(head),
        })
    }

    /// Фразы, в которых стоят эти слова.
    pub fn lines(&self) -> &'a [TranscriptLine] {
        &self.lines[self.first.0..=self.last.0]
    }

    pub fn contains(&self, row: usize, word: usize) -> bool {
        (self.first..=self.last).contains(&(row, word))
    }

    /// Первое выделенное слово, если выделение начинается в этой фразе.
    pub fn first_in(&self, row: usize) -> Option<usize> {
        (self.first.0 == row).then_some(self.first.1)
    }

    fn placed(&self) -> impl Iterator<Item = (WordPlace, &'a TranscriptWord)> + Clone + use<'a> {
        let lines = self.lines.iter().enumerate();
        lines.flat_map(|(row, line)| {
            let words = line.words.iter().enumerate();
            words.map(move |(place, word)| ((row, place), word))
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = &'a TranscriptWord> + Clone + use<'a> {
        let range = self.first..=self.last;
        let words = self.placed();
        words.filter_map(move |(place, word)| range.contains(&place).then_some(word))
    }

    /// Где всё это звучит: от начала первого до конца последнего. Вырезанное слово стоит на шве и длины не имеет.
    pub fn heard(&self) -> Option<(Time, Time)> {
        let from = self.iter().map(|word| word.start).min()?;
        let to = self.iter().map(|word| word.end).max()?;
        Some((from, to))
    }

    /// Эти слова текстом, фраза за фразой.
    pub fn text(&self) -> String {
        let rows = self.first.0..=self.last.0;
        let phrases = rows.filter_map(|row| {
            let line = &self.lines[row];
            let from = if row == self.first.0 { self.first.1 } else { 0 };
            let last = line.words.len().checked_sub(1)?;
            let to = if row == self.last.0 {
                self.last.1
            } else {
                last
            };
            let (first, last) = (line.words.get(from)?, line.words.get(to)?);
            line.text
                .get(first.text.start..last.text.end)
                .map(str::trim)
        });
        phrases.collect::<Vec<_>>().join(" ")
    }

    /// Есть ли что вырезать.
    pub fn has_heard(&self) -> bool {
        self.iter().any(|word| word.cut.is_none())
    }

    /// Есть ли что вернуть.
    pub fn has_cut(&self) -> bool {
        self.iter().any(|word| word.cut.is_some())
    }

    /// Сколько всё это звучит, вместе с вырезанным.
    pub fn length(&self) -> Time {
        let words = self.iter().map(|word| match word.cut {
            Some(cut) => cut.to.ticks() - cut.from.ticks(),
            None => word.end.ticks() - word.start.ticks(),
        });
        Time::from_ticks(words.sum())
    }

    pub fn correctable(&self) -> Option<Correctable<'a>> {
        if self.first.0 != self.last.0 || self.has_cut() {
            return None;
        }
        let line = &self.lines[self.first.0];
        let words = &line.words[self.first.1..=self.last.1];
        let (first, last) = (words.first()?, words.last()?);
        // Обратный ход и переставленные куски исправляют по одному слову.
        let said = first.said.start..last.said.end;
        if said.is_empty() || first.said.media != last.said.media {
            return None;
        }
        let start = words.iter().map(|word| word.start).min()?;
        let end = words.iter().map(|word| word.end).max()?;
        Some(Correctable {
            text: line.text.get(first.text.start..last.text.end)?.trim_end(),
            media: first.said.media,
            start: said.start,
            end: said.end,
            heard: TimeRange::new(start, end).ok()?,
        })
    }

    /// Какое время вырезать, чтобы этих слов не стало. Из двух пауз вокруг них остаётся
    /// длинная, а короткая уходит вместе со словами: иначе на их месте осталась бы дыра.
    /// `None` — звучащих слов среди выделенных нет.
    pub fn cut_range(&self, rate: FrameRate, montage_end: Time) -> Option<TimeRange> {
        let heard = self.iter().filter(|word| word.cut.is_none());
        let start = heard.clone().map(|word| word.start).min()?.ticks();
        let end = heard.map(|word| word.end).max()?.ticks();
        let (before, after) = self.silence_around(start, end, montage_end);
        let kept = KEPT_SILENCE.min(before / 2).min(after / 2);
        let (from, to) = if before.min(after) > LONGEST_PAUSE {
            (start - KEPT_SILENCE, end + KEPT_SILENCE)
        } else if before >= after {
            (start - kept, end + after - kept)
        } else {
            (start - before + kept, end + kept)
        };
        let [from, to] = [from, to].map(|at| rate.nearest_frame_start(Time::from_ticks(at)));
        // Слово короче кадра: меньше кадра не вырезать.
        let frame = rate.frame_duration().ticks();
        let to = to.max(rate.nearest_frame_start(Time::from_ticks(from.ticks() + frame)));
        TimeRange::new(from, to).ok()
    }

    /// Сколько молчат перед отрезком и после него.
    fn silence_around(&self, start: i64, end: i64, montage_end: Time) -> (i64, i64) {
        let selected = self.first..=self.last;
        let others = self.placed();
        let others = others
            .filter(|(place, word)| word.cut.is_none() && !selected.contains(place))
            .map(|(_, word)| (word.start.ticks(), word.end.ticks()));
        // Фраза, в которой слова ещё не найдены, занимает своё время целиком.
        let wordless = self.lines.iter().filter(|line| line.words.is_empty());
        let wordless = wordless.map(|line| (line.start.ticks(), line.end.ticks()));
        let (mut spoken_until, mut spoken_from) = (0, montage_end.ticks().max(end));
        for (from, to) in others.chain(wordless) {
            if from < start {
                spoken_until = spoken_until.max(to.min(start));
            }
            if to > end {
                spoken_from = spoken_from.min(from.max(end));
            }
        }
        (start - spoken_until, spoken_from - end)
    }

    /// Что вернуть на монтаж: выделенные слова и половину пауз до вырезанных соседей.
    pub fn cut_places(&self, rate: FrameRate) -> Vec<CutPlace> {
        let mut places: Vec<CutPlace> = Vec::new();
        for cut in self.iter().filter_map(|word| word.cut) {
            match places.iter_mut().find(|place| place.before == cut.before) {
                Some(place) => {
                    place.from = place.from.min(cut.from);
                    place.to = place.to.max(cut.to);
                }
                None => places.push(cut),
            }
        }
        for place in &mut places {
            let neighbours = self.placed().filter_map(|(_, word)| word.cut);
            let neighbours = neighbours.filter(|cut| cut.before == place.before);
            let Range { start, end } = place.from..place.to;
            let previous = neighbours.clone().filter(|cut| cut.from < start);
            let previous = previous.map(|cut| cut.to.min(start)).max();
            let next = neighbours.filter(|cut| cut.to > end);
            let next = next.map(|cut| cut.from.max(end)).min();
            let border = |one: Time, other: Time| {
                let middle = one.ticks().midpoint(other.ticks());
                rate.nearest_frame_start(Time::from_ticks(middle))
            };
            // Крайнее слово возвращает всё до самого шва.
            place.from = previous.map_or(Time::ZERO, |previous| border(previous, start));
            place.to = next.map_or(Time::from_ticks(i64::MAX), |next| border(end, next));
        }
        places
    }

    /// Начало выделенного на монтаже.
    pub fn start(&self) -> Option<Time> {
        self.iter().map(|word| word.start).min()
    }
}

/// Весь вырезанный кусок, к которому относится слово. Звучащее слово — само по себе.
pub fn piece_of(line: &TranscriptLine, word: usize) -> Option<WordSpan> {
    let pointed = line.words.get(word)?;
    let Some(cut) = pointed.cut else {
        return Some(WordSpan::single(WordKey::of(pointed)));
    };
    let is_same = |word: &TranscriptWord| word.cut.is_some_and(|other| other.before == cut.before);
    let before = line.words[..word].iter().rev();
    let before = before.take_while(|word| is_same(word)).count();
    let after = line.words[word..].iter();
    let after = after.take_while(|word| is_same(word)).count();
    Some(WordSpan {
        anchor: WordKey::of(&line.words[word - before]),
        head: WordKey::of(&line.words[word + after - 1]),
    })
}

#[cfg(test)]
#[path = "speech_selection_tests.rs"]
mod tests;
