//! Когда звучит каждое слово титра.
//!
//! Время отсчитывается от начала клипа, как у ключей: клип можно двигать и резать, а слово
//! остаётся на своём звуке. Слова за краями клипа не забываются: растянутый обратно, он снова
//! знает, когда они звучат.
use crate::model::time::Time;
use std::ops::Range;

/// Отрезок текста и время, за которое его произносят.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordTime {
    /// Байты строки.
    pub text: Range<usize>,
    /// Может быть и раньше начала клипа.
    pub start: Time,
    pub end: Time,
}

essence::essence! {
    struct WordTime { text, start, end }
}

/// Отрезки по порядку текста, без наложений.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WordTimes(Vec<WordTime>);

essence::essence! { struct WordTimes(own) }

impl WordTimes {
    /// Времена из файла или от распознавания. `None` — они не подходят к тексту.
    pub fn restore(words: Vec<WordTime>, text: &str) -> Option<Self> {
        let mut reached = 0;
        for word in &words {
            let Range { start, end } = word.text;
            let fits = start >= reached
                && start < end
                && text.is_char_boundary(start)
                && text.is_char_boundary(end)
                && word.start <= word.end;
            if !fits {
                return None;
            }
            reached = end;
        }
        Some(Self(words))
    }

    pub fn as_slice(&self) -> &[WordTime] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Начало клипа сместилось: все слова отодвигаются от него на `by`.
    pub(crate) fn shift(&mut self, by: Time) {
        let moved = |at: Time| Time::from_ticks(at.ticks().saturating_add(by.ticks()));
        for word in &mut self.0 {
            (word.start, word.end) = (moved(word.start), moved(word.end));
        }
    }

    /// Время от `from` до `to` вырезано: всё, что звучало позже, наступает раньше.
    pub(crate) fn close_gap(&mut self, from: Time, to: Time) {
        let moved = |at: Time| {
            let passed = at.clamp(from, to).ticks() - from.ticks();
            Time::from_ticks(at.ticks() - passed)
        };
        for word in &mut self.0 {
            (word.start, word.end) = (moved(word.start), moved(word.end));
        }
    }

    /// Подстраивает отрезки под правку текста: `removed` заменили на `inserted` байт.
    /// Исправленное слово звучит тогда же, когда звучало прежнее.
    pub(crate) fn follow_edit(&mut self, removed: Range<usize>, inserted: usize) {
        let grown = inserted as isize - removed.len() as isize;
        let filled = removed.start..removed.start + inserted;
        let mut words: Vec<WordTime> = Vec::with_capacity(self.0.len());
        // Место уже собранного отрезка, которому досталось набранное.
        let mut owner: Option<usize> = None;
        for mut word in self.0.drain(..) {
            let Range { start, end } = word.text;
            let is_before = end < removed.start || (end == removed.start && !removed.is_empty());
            if is_before {
                words.push(word);
                continue;
            }
            if start >= removed.end {
                word.text = start.saturating_add_signed(grown)..end.saturating_add_signed(grown);
                words.push(word);
                continue;
            }
            // Правка задела слово или продолжила его.
            let from = start.min(filled.start);
            let to = if end > removed.end {
                end.saturating_add_signed(grown)
            } else {
                filled.end
            };
            match owner {
                // Набранное заменило сразу несколько слов: время у них теперь общее.
                Some(place) if inserted > 0 => {
                    let shared = &mut words[place];
                    shared.text.end = shared.text.end.max(to);
                    shared.end = shared.end.max(word.end);
                }
                _ => {
                    word.text = match owner {
                        // Стёртое посередине: хвост второго слова начинается с места правки.
                        Some(_) => filled.start..to,
                        None => from..to,
                    };
                    owner = Some(words.len());
                    words.push(word);
                }
            }
        }
        words.retain(|word| !word.text.is_empty());
        self.0 = words;
    }

    /// Когда от начала клипа начинает звучать каждое слово текста. Слова разделяют пробелы и
    /// переносы. Слова без своего времени делят поровну свободное место между соседями, а если
    /// времени нет ни у кого — делят всю длину клипа по числу букв.
    pub fn starts(&self, text: &str, length: Time) -> Vec<Time> {
        let words: Vec<Range<usize>> = words_of(text).collect();
        if self.0.is_empty() {
            return shared_by_letters(text, &words, length);
        }
        let known: Vec<Option<(Time, Time)>> =
            words.iter().map(|word| self.time_of(word)).collect();
        let mut starts = Vec::with_capacity(words.len());
        let mut heard_until = Time::ZERO;
        let mut index = 0;
        while index < known.len() {
            if let Some((start, end)) = known[index] {
                starts.push(start);
                heard_until = end;
                index += 1;
                continue;
            }
            let gap = known[index..].iter().take_while(|time| time.is_none());
            let gap = gap.count();
            let next = known.get(index + gap).copied().flatten();
            let until = next.map_or(length, |(start, _)| start).max(heard_until);
            let free = until.ticks().saturating_sub(heard_until.ticks());
            starts.extend((0..gap as i64).map(|place| {
                let passed = free / gap as i64 * place;
                Time::from_ticks(heard_until.ticks().saturating_add(passed))
            }));
            index += gap;
        }
        // Движок ищет звучащее слово делением пополам, поэтому порядок обязан быть строгим.
        for index in 1..starts.len() {
            starts[index] = starts[index].max(starts[index - 1]);
        }
        starts
    }

    /// Время слова, занимающего байты `word`.
    fn time_of(&self, word: &Range<usize>) -> Option<(Time, Time)> {
        let first = self.0.partition_point(|known| known.text.end <= word.start);
        let inside = self.0[first..]
            .iter()
            .take_while(|known| known.text.start < word.end);
        let (mut start, mut end) = (None, None);
        for known in inside {
            // Отрезок мог распасться на два слова: каждому достаётся своя доля.
            start = start.or(Some(known.moment_at(word.start)));
            end = Some(known.moment_at(word.end));
        }
        start.zip(end)
    }
}

impl WordTime {
    /// Когда звучит байт `at`; за краями отрезка — ближайший край.
    fn moment_at(&self, at: usize) -> Time {
        let inside = at.clamp(self.text.start, self.text.end) - self.text.start;
        let length = i128::from(self.end.ticks()) - i128::from(self.start.ticks());
        let passed = length * inside as i128 / self.text.len().max(1) as i128;
        Time::from_ticks(self.start.ticks().saturating_add(passed as i64))
    }
}

/// Байты каждого слова: всё между пробелами и переносами.
pub fn words_of(text: &str) -> impl Iterator<Item = Range<usize>> {
    let start_of = |word: &str| word.as_ptr().addr() - text.as_ptr().addr();
    text.split_whitespace()
        .map(move |word| start_of(word)..start_of(word) + word.len())
}

/// Делит время `length` между словами по числу букв: когда начинается каждое.
pub(crate) fn shared_by_letters(text: &str, words: &[Range<usize>], length: Time) -> Vec<Time> {
    let letters = |word: &Range<usize>| text[word.clone()].chars().count() as i128;
    let total: i128 = words.iter().map(letters).sum();
    let mut passed = 0;
    let starts = words.iter().map(|word| {
        let start = i128::from(length.ticks()) * passed / total.max(1);
        passed += letters(word);
        Time::from_ticks(start as i64)
    });
    starts.collect()
}

impl crate::model::weight::Weight for WordTimes {
    fn heap(&self) -> usize {
        self.0.capacity() * size_of::<WordTime>()
    }
}

#[cfg(test)]
#[path = "speech_tests.rs"]
mod tests;
