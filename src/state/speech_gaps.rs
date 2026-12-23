//! Паузы и запинки: где они и что от них останется.
//!
//! Чистый расчёт по словам монтажа. Пауза — молчание между двумя словами одного непрерывного
//! куска: клип без речи, поставленный между фразами, паузой не считается. Если в это время
//! говорит кто-то ещё, это тоже не пауза.
use super::{
    speech_selection::WordKey,
    transcript::{RunId, SaidAt, Seam, TranscriptLine},
};
use crate::model::{
    project::CutPlace,
    settings::FrameRate,
    time::{Time, TimeRange},
};
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
};

/// Какие места предлагать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GapRules {
    pub shortens_pauses: bool,
    /// Пауза короче этого — обычное дыхание речи.
    pub longer_than: Time,
    /// Сколько тишины остаётся от паузы.
    pub leave: Time,
    /// Убирать ли «эээ» и «ммм».
    pub cuts_hums: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapKind {
    Pause,
    /// Голос без слов, вместе с тишиной вокруг него.
    Hum,
}

/// Место, которое узнают и после правок: каким оно идёт по счёту после слова файла.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GapKey {
    after: SaidAt,
    number: usize,
}

/// Место, которое можно укоротить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeechGap {
    pub key: GapKey,
    pub kind: GapKind,
    /// Слово, после которого оно стоит.
    pub after: WordKey,
    /// Сколько длится сама пауза или сама запинка.
    pub length: Time,
    /// Что вырезать из монтажа.
    pub cut: TimeRange,
}

/// Уже вырезанное место, в котором не было слов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutGap {
    pub after: WordKey,
    pub at: Time,
    pub place: CutPlace,
}

impl CutGap {
    pub fn length(&self) -> Time {
        Time::from_ticks(self.place.to.ticks() - self.place.from.ticks())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoundGaps {
    /// По порядку монтажа; друг на друга не заходят.
    pub open: Vec<SpeechGap>,
    pub cut: Vec<CutGap>,
}

impl FoundGaps {
    pub fn find(
        lines: &[TranscriptLine],
        seams: &[Seam],
        rules: &GapRules,
        rate: FrameRate,
    ) -> Self {
        Self {
            open: open_gaps(lines, rules, rate),
            cut: cut_gaps(lines, seams),
        }
    }

    /// Места, которые решили укоротить.
    pub fn chosen<'a>(
        &'a self,
        skipped: &'a HashSet<GapKey>,
    ) -> impl Iterator<Item = &'a SpeechGap> + Clone {
        let open = self.open.iter();
        open.filter(|gap| !skipped.contains(&gap.key))
    }
}

/// Слово на монтаже.
#[derive(Clone, Copy)]
struct Heard {
    start: i64,
    end: i64,
    /// `None`: фраза, слова которой не найдены.
    word: Option<WordKey>,
    said: Option<SaidAt>,
}

/// Всё, что слышно в одном непрерывном куске, по порядку.
#[derive(Default)]
struct Run {
    heard: Vec<Heard>,
    hums: Vec<Range<i64>>,
}

fn runs(lines: &[TranscriptLine]) -> BTreeMap<RunId, Run> {
    let mut runs = BTreeMap::<_, Run>::new();
    for line in lines {
        let run = runs.entry(line.run).or_default();
        if line.words.is_empty() {
            run.heard.push(Heard {
                start: line.start.ticks(),
                end: line.end.ticks(),
                word: None,
                said: None,
            });
        }
        let words = line.words.iter().filter(|word| word.cut.is_none());
        run.heard.extend(words.map(|word| Heard {
            start: word.start.ticks(),
            end: word.end.ticks(),
            word: Some(WordKey::of(word)),
            said: Some(word.said),
        }));
        let hums = line.hums.iter();
        run.hums
            .extend(hums.map(|hum| hum.start().ticks()..hum.end().ticks()));
    }
    for run in runs.values_mut() {
        run.heard.sort_by_key(|heard| (heard.start, heard.end));
        run.hums.sort_by_key(|hum| hum.start);
    }
    runs
}

fn open_gaps(lines: &[TranscriptLine], rules: &GapRules, rate: FrameRate) -> Vec<SpeechGap> {
    let runs = runs(lines);
    let mut found = Vec::new();
    for (id, run) in &runs {
        let others = voices_beside(&runs, *id);
        for pair in run.heard.windows(2) {
            let (Some(after), Some(said)) = (pair[0].word, pair[0].said) else {
                continue;
            };
            let gap = pair[0].end..pair[1].start;
            if gap.is_empty() {
                continue;
            }
            let own = between(&run.hums, &gap);
            let foreign = between(&others, &gap);
            let trims = if rules.cuts_hums && !own.is_empty() && foreign.is_empty() {
                without_hums(&gap, &own, rules).into_iter().collect()
            } else if rules.shortens_pauses {
                // Чужой голос и оставленная запинка делят паузу на части.
                let walls = merged([own, foreign].concat());
                shorter_pauses(&gap, &walls, rules, rate)
            } else {
                Vec::new()
            };
            let trims = trims.into_iter().enumerate();
            found.extend(trims.filter_map(|(number, trim)| {
                Some(SpeechGap {
                    key: GapKey {
                        after: said,
                        number,
                    },
                    kind: trim.kind,
                    after,
                    length: Time::from_ticks(trim.length),
                    cut: on_frames(trim.cut, trim.kind, rate)?,
                })
            }));
        }
    }
    // Двое молчат разом: одну и ту же тишину вырезают один раз.
    found.sort_by_key(|gap| (gap.cut.start(), gap.cut.end()));
    let mut reached = Time::ZERO;
    found.retain(|gap| {
        let is_free = gap.cut.start() >= reached;
        if is_free {
            reached = gap.cut.end();
        }
        is_free
    });
    found
}

/// Что звучит рядом с куском на других дорожках: отрезки по порядку, друг на друга не заходят.
fn voices_beside(runs: &BTreeMap<RunId, Run>, id: RunId) -> Vec<Range<i64>> {
    let own = &runs[&id].heard;
    let (Some(first), Some(last)) = (own.first(), own.last()) else {
        return Vec::new();
    };
    let near = first.end..last.start;
    let others = runs.iter().filter(|(other, _)| **other != id);
    let voices = others.flat_map(|(_, run)| {
        let words = run.heard.iter().map(|heard| heard.start..heard.end);
        words.chain(run.hums.iter().cloned())
    });
    let voices = voices.filter(|voice| voice.start < near.end && voice.end > near.start);
    merged(voices.collect())
}

fn merged(mut voices: Vec<Range<i64>>) -> Vec<Range<i64>> {
    voices.sort_by_key(|voice| voice.start);
    let mut result: Vec<Range<i64>> = Vec::with_capacity(voices.len());
    for voice in voices {
        match result.last_mut().filter(|last| voice.start <= last.end) {
            Some(last) => last.end = last.end.max(voice.end),
            None => result.push(voice),
        }
    }
    result
}

/// Части отрезков, которые попали в промежуток.
fn between(voices: &[Range<i64>], gap: &Range<i64>) -> Vec<Range<i64>> {
    let first = voices.partition_point(|voice| voice.end <= gap.start);
    let near = voices[first..].iter();
    near.take_while(|voice| voice.start < gap.end)
        .map(|voice| voice.start.max(gap.start)..voice.end.min(gap.end))
        .collect()
}

struct Trim {
    kind: GapKind,
    length: i64,
    cut: Range<i64>,
}

/// Тишина промежутка между отрезками, где кто-то звучит.
fn silences(gap: &Range<i64>, walls: &[Range<i64>]) -> Vec<Range<i64>> {
    let starts = std::iter::once(gap.start).chain(walls.iter().map(|wall| wall.end));
    let ends = walls.iter().map(|wall| wall.start);
    let ends = ends.chain(std::iter::once(gap.end));
    starts.zip(ends).map(|(start, end)| start..end).collect()
}

fn length(range: &Range<i64>) -> i64 {
    range.end - range.start
}

/// Длинные паузы теряют середину: у обоих соседних слов остаётся поровну тишины.
fn shorter_pauses(
    gap: &Range<i64>,
    walls: &[Range<i64>],
    rules: &GapRules,
    rate: FrameRate,
) -> Vec<Trim> {
    let leave = rules.leave.ticks();
    // Края вырезанного стоят на границах кадров, и от паузы остаётся чуть больше, чем просили.
    // Второй раз такую не предлагают.
    let shortest = leave + 2 * rate.frame_duration().ticks();
    let silences = silences(gap, walls).into_iter();
    silences
        .filter(|silence| length(silence) > rules.longer_than.ticks().max(shortest))
        .map(|silence| Trim {
            kind: GapKind::Pause,
            length: length(&silence),
            cut: silence.start + leave / 2..silence.end - leave / 2,
        })
        .collect()
}

/// Запинки уходят вместе с короткими паузами вокруг. Остаётся самая длинная из них, как после
/// вырезанного слова, а слишком длинная заодно укорачивается.
fn without_hums(gap: &Range<i64>, hums: &[Range<i64>], rules: &GapRules) -> Option<Trim> {
    let silences = silences(gap, hums);
    let longest = silences.iter().map(length).max()?;
    let left = if rules.shortens_pauses && longest > rules.longer_than.ticks() {
        rules.leave.ticks().min(longest)
    } else {
        longest
    };
    let (before, after) = (length(silences.first()?), length(silences.last()?));
    let from_end = after.min(left - before.min(left / 2));
    let from_start = before.min(left - from_end);
    Some(Trim {
        kind: GapKind::Hum,
        length: hums.iter().map(length).sum(),
        cut: gap.start + from_start..gap.end - from_end,
    })
}

/// Ставит вырезаемое на границы кадров. Паузу лучше недорезать, чем задеть слово.
fn on_frames(cut: Range<i64>, kind: GapKind, rate: FrameRate) -> Option<TimeRange> {
    let (start, end) = (Time::from_ticks(cut.start), Time::from_ticks(cut.end));
    let (from, to) = match kind {
        GapKind::Pause => {
            let floor = rate.frame_start_at(start);
            let next = Time::from_ticks(start.ticks() + rate.frame_duration().ticks());
            let from = if floor == start {
                start
            } else {
                rate.frame_start_at(next)
            };
            (from, rate.frame_start_at(end))
        }
        // Запинка уходит целиком: её обрывок слышнее, чем полкадра тишины.
        GapKind::Hum => (
            rate.nearest_frame_start(start),
            rate.nearest_frame_start(end),
        ),
    };
    TimeRange::new(from, to).ok()
}

/// Вырезанные места без слов. Вычеркнутые слова и так видны в тексте.
fn cut_gaps(lines: &[TranscriptLine], seams: &[Seam]) -> Vec<CutGap> {
    let words = || lines.iter().flat_map(|line| &line.words);
    let with_words: HashSet<_> = words()
        .filter_map(|word| word.cut)
        .map(|cut| cut.before)
        .collect();
    let mut heard: Vec<_> = words().filter(|word| word.cut.is_none()).collect();
    heard.sort_by_key(|word| word.end);
    let silent = seams
        .iter()
        .filter(|seam| !with_words.contains(&seam.missing.before));
    silent
        .filter_map(|seam| {
            let spoken = heard.partition_point(|word| word.end <= seam.at);
            Some(CutGap {
                after: WordKey::of(heard[spoken.checked_sub(1)?]),
                at: seam.at,
                place: seam.missing,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "speech_gaps_tests.rs"]
mod tests;
