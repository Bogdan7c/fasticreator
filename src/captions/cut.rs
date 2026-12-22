//! Где кончается одна подпись и начинается другая.
//!
//! Речь делится по паузам всегда, а внутри них — так, чтобы подписи вышли ровными, кончались на
//! знаках препинания и не обрывались на предлоге. Лучший способ находится перебором: у каждого
//! слова помнится лучшая разбивка всего, что до него.
use super::Limits;
use crate::model::{
    text::{WordTimes, words_of},
    time::{TICKS_PER_SECOND, Time},
};
use crate::state::transcript::TranscriptLine;
use std::ops::Range;

/// Молчание, через которое подпись не тянется.
const SILENCE: Time = Time::from_ticks(TICKS_PER_SECOND * 6 / 10);
/// Короче этого подпись не успевают прочитать.
const TOO_SHORT: Time = Time::from_ticks(TICKS_PER_SECOND * 8 / 10);

/// Насколько плохо то, чего лучше избегать. Единица — цена почти пустой подписи.
mod cost {
    /// Подпись продолжается за концом предложения.
    pub(super) const NEXT_SENTENCE: f32 = 1.0;
    /// Подпись обрывается посреди мысли.
    pub(super) const MID_THOUGHT: f32 = 0.3;
    /// Предлог или союз остался в конце без своего слова.
    pub(super) const HANGING_WORD: f32 = 0.3;
    pub(super) const TOO_SHORT: f32 = 0.5;
}

/// Что стоит после слова.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Nothing,
    /// Запятая и ей подобные.
    Clause,
    Sentence,
}

/// Слово речи вместе со своими знаками препинания.
#[derive(Debug, Clone)]
struct Word<'a> {
    text: &'a str,
    start: Time,
    end: Time,
    /// Ширина в буквах.
    width: usize,
    /// Перед словом был пробел: у китайского и японского его нет.
    is_apart: bool,
    stop: Stop,
}

/// Подпись, время которой ещё не подогнано под соседей.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Piece {
    pub(super) text: String,
    /// Где в тексте и когда на монтаже звучит каждое слово.
    pub(super) words: Vec<(Range<usize>, Time, Time)>,
}

pub(super) fn cut(lines: &[TranscriptLine], limits: &Limits) -> Vec<Piece> {
    let words: Vec<Word<'_>> = lines.iter().flat_map(words_of_line).collect();
    let is_break = |before: &Word<'_>, after: &Word<'_>| {
        let silence = after.start.ticks() - before.end.ticks();
        // Назад время идёт, когда двое говорят разом: смешивать их слова нельзя.
        silence >= SILENCE.ticks() || after.start < before.start
    };
    words
        .chunk_by(|before, after| !is_break(before, after))
        .flat_map(|run| cut_run(run, limits))
        .collect()
}

fn words_of_line(line: &TranscriptLine) -> Vec<Word<'_>> {
    let word = |range: Range<usize>, start, end| {
        let text = line.text.get(range.clone())?;
        let before = line.text[..range.start].chars().next_back();
        Some(Word {
            text: text.trim(),
            start,
            end,
            width: width_of(text.trim()),
            is_apart: before.is_none_or(char::is_whitespace),
            stop: stop_after(text),
        })
    };
    if !line.words.is_empty() {
        let words = line.words.iter();
        return words
            .filter_map(|known| word(known.text.clone(), known.start, known.end))
            .collect();
    }
    // Места слов ещё не найдены: фраза делится по буквам.
    let length = Time::from_ticks(line.end.ticks().saturating_sub(line.start.ticks()));
    let on_timeline = |local: Time| Time::from_ticks(line.start.ticks() + local.ticks());
    let starts = WordTimes::default().starts(&line.text, length);
    let ends = starts.iter().skip(1).copied().chain([length]);
    words_of(&line.text)
        .zip(starts.iter().copied().zip(ends))
        .filter_map(|(range, (start, end))| word(range, on_timeline(start), on_timeline(end)))
        .collect()
}

fn stop_after(word: &str) -> Stop {
    let quotes = |sign: char| matches!(sign, '"' | '»' | '”' | '’' | '\'' | ')' | ']');
    let bare = word.trim_end().trim_end_matches(quotes);
    match bare.chars().next_back() {
        Some('.' | '!' | '?' | '…' | '。' | '！' | '？') => Stop::Sentence,
        Some(',' | ';' | ':' | '—' | '–' | '、' | '，') => Stop::Clause,
        _ => Stop::Nothing,
    }
}

/// Ширина текста в буквах: иероглиф занимает две.
fn width_of(text: &str) -> usize {
    let wide = |sign: char| matches!(u32::from(sign), 0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60);
    text.chars()
        .map(|sign| if wide(sign) { 2 } else { 1 })
        .sum()
}

/// Делит слова, между которыми нет пауз.
fn cut_run(run: &[Word<'_>], limits: &Limits) -> Vec<Piece> {
    // Лучшая цена первых `index` слов и место, где начинается их последняя подпись.
    let mut best = vec![(0.0_f32, 0_usize)];
    for end in 1..=run.len() {
        let mut found = (f32::INFINITY, end - 1);
        for start in (0..end).rev() {
            let piece = &run[start..end];
            let Some(own) = cost_of(piece, end == run.len(), limits) else {
                break;
            };
            let total = best[start].0 + own;
            if total < found.0 {
                found = (total, start);
            }
        }
        best.push(found);
    }
    let mut pieces = Vec::new();
    let mut end = run.len();
    while end > 0 {
        let start = best[end].1;
        pieces.push(piece_of(&run[start..end], limits));
        end = start;
    }
    pieces.reverse();
    pieces
}

/// Цена подписи из этих слов. `None` — столько слов в неё не помещается.
fn cost_of(words: &[Word<'_>], is_last: bool, limits: &Limits) -> Option<f32> {
    let (first, last) = (words.first()?, words.last()?);
    let length = last.end.ticks().saturating_sub(first.start.ticks());
    let is_alone = words.len() == 1;
    let fits = words.len() <= limits.words
        && length <= limits.longest.ticks()
        && line_break(words, limits).is_ok();
    // Одно слово показать надо, каким бы длинным оно ни было: его перенесёт сам титр.
    if !fits && !is_alone {
        return None;
    }
    let by_letters = width_together(words) as f32 / (limits.line * limits.lines) as f32;
    let by_words = words.len() as f32 / limits.words as f32;
    let empty = 1.0 - by_letters.max(by_words).min(1.0);
    let mut cost = empty * empty;
    let inside = &words[..words.len() - 1];
    let sentences = inside.iter().filter(|word| word.stop == Stop::Sentence);
    cost += sentences.count() as f32 * cost::NEXT_SENTENCE;
    if length < TOO_SHORT.ticks() {
        cost += cost::TOO_SHORT;
    }
    if !is_last && last.stop == Stop::Nothing {
        cost += cost::MID_THOUGHT;
        if is_hanging(last) {
            cost += cost::HANGING_WORD;
        }
    }
    Some(cost)
}

/// Предлоги, союзы и артикли коротки в любом языке.
fn is_hanging(word: &Word<'_>) -> bool {
    word.is_apart && word.width <= 2 && word.stop == Stop::Nothing
}

fn width_together(words: &[Word<'_>]) -> usize {
    let spaces = words.iter().skip(1).filter(|word| word.is_apart).count();
    words.iter().map(|word| word.width).sum::<usize>() + spaces
}

/// Текст не помещается в отведённые строки.
struct TooLong;

/// Перед каким словом начинается вторая строка. `None` — хватает одной.
fn line_break(words: &[Word<'_>], limits: &Limits) -> Result<Option<usize>, TooLong> {
    if width_together(words) <= limits.line {
        return Ok(None);
    }
    if limits.lines < 2 {
        return Err(TooLong);
    }
    let breaks = (1..words.len()).filter_map(|place| {
        let (upper, lower) = words.split_at(place);
        let (upper_width, lower_width) = (width_together(upper), width_together(lower));
        if upper_width.max(lower_width) > limits.line {
            return None;
        }
        let last = upper.last()?;
        // Ровные строки лучше, но рвать на запятой приятнее, а на предлоге — хуже.
        let mut cost = upper_width.abs_diff(lower_width) as i32;
        match last.stop {
            Stop::Nothing if is_hanging(last) => cost += 8,
            Stop::Nothing => {}
            Stop::Clause | Stop::Sentence => cost -= 8,
        }
        Some((cost, place))
    });
    breaks.min().map(|(_, place)| Some(place)).ok_or(TooLong)
}

fn piece_of(words: &[Word<'_>], limits: &Limits) -> Piece {
    let second_line = line_break(words, limits).unwrap_or(None);
    let mut text = String::new();
    let mut places = Vec::with_capacity(words.len());
    for (index, word) in words.iter().enumerate() {
        if second_line == Some(index) {
            text.push('\n');
        } else if index > 0 && word.is_apart {
            text.push(' ');
        }
        let from = text.len();
        text.push_str(word.text);
        places.push((from..text.len(), word.start, word.end));
    }
    Piece {
        text,
        words: places,
    }
}
