//! Речь монтажа: какие места файлов нужны текстом и куда каждая фраза попадает на таймлайне.
use crate::engine::{
    automation::SoundAutomation,
    plan::{MontagePlan, PlaybackPlan, PlaybackSource, PlaybackTrack, track::PlaybackClip},
    to_media_time, to_project_time,
};
use crate::model::{
    ids::{ClipId, CompoundId, MediaId},
    media::MediaKind,
    project::{ClipContent, ClipMotion, CutPlace, TrackKind},
    sound_care::SoundRole,
    speech_fixes::{SpeechFix, SpeechFixes},
    time::Time,
};
use crate::state::transcript::{SaidAt, TranscriptLine, TranscriptWord};
use media_engine::{
    time::MediaRange,
    transcript::{SpeechNeed, Spoken, Transcripts},
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    rc::Rc,
};

/// Монтаж, в котором ищут речь.
///
/// Слушается всё, что зритель слышит, кроме дорожек с музыкой: заглушённая камера рядом с
/// петличкой иначе повторила бы каждую фразу дважды. «Соло» не считается — это временное
/// прослушивание, а не решение о фильме.
pub(crate) struct SpokenMontage<'a> {
    plan: &'a PlaybackPlan,
    automation: &'a SoundAutomation,
    /// Файлы, которых сейчас нет на месте.
    offline: &'a HashSet<MediaId>,
    sources: HashMap<MediaId, &'a PlaybackSource>,
    fixes: SpeechFixes,
}

impl<'a> SpokenMontage<'a> {
    pub(crate) fn new(
        plan: &'a PlaybackPlan,
        automation: &'a SoundAutomation,
        offline: &'a HashSet<MediaId>,
        fixes: &SpeechFixes,
    ) -> Self {
        let sources = plan.sources().iter();
        Self {
            plan,
            automation,
            offline,
            fixes: fixes.clone(),
            sources: sources
                .map(|source| (source.resolved().media(), source))
                .collect(),
        }
    }

    /// Отрезки файлов, речь в которых нужна текстом. Первым идёт то, что ближе к моменту `near`.
    pub(crate) fn needs(&self, near: Time) -> Vec<SpeechNeed> {
        let mut needs = Vec::new();
        self.collect_needs(self.plan.montage(), near, &mut HashSet::new(), &mut needs);
        needs
    }

    fn collect_needs(
        &self,
        montage: &MontagePlan,
        near: Time,
        seen: &mut HashSet<ClipId>,
        needs: &mut Vec<SpeechNeed>,
    ) {
        let mut clips: Vec<_> = self.speaking_tracks(montage).flat_map(speaking).collect();
        clips.sort_by_key(|clip| distance(clip, near));
        for clip in clips {
            // Один составной клип бывает показан много раз, а слушать его достаточно однажды.
            if !seen.insert(clip.id()) {
                continue;
            }
            let timeline = clip.timeline();
            let focus = clip.source_time_at(near.clamp(timeline.start(), timeline.end()));
            match clip.content() {
                ClipContent::Media(media) => {
                    if let Some(source) = self.file(*media, clip) {
                        let material = clip.source_range();
                        needs.push(SpeechNeed {
                            source: source.to_owned(),
                            start: to_media_time(material.start()),
                            end: to_media_time(material.end()),
                            focus: to_media_time(focus),
                        });
                    }
                }
                ClipContent::Compound(compound) => {
                    if let Some(inside) = self.plan.compound(*compound) {
                        self.collect_needs(inside, focus, seen, needs);
                    }
                }
                ClipContent::Text { .. } | ClipContent::Adjustment => {}
            }
        }
    }

    /// Фразы монтажа по порядку.
    pub(crate) fn lines(&self, transcripts: &Transcripts) -> Vec<TranscriptLine> {
        self.lines_in(self.plan.montage(), transcripts, &mut HashMap::new())
    }

    fn lines_in(
        &self,
        montage: &MontagePlan,
        transcripts: &Transcripts,
        compounds: &mut HashMap<CompoundId, Rc<[TranscriptLine]>>,
    ) -> Vec<TranscriptLine> {
        let mut lines = Vec::new();
        for track in self.speaking_tracks(montage) {
            let clips: Vec<&PlaybackClip> = speaking(track).collect();
            for run in clips.chunk_by(|clip, next| clip.cut_before(next).is_some()) {
                match run[0].content() {
                    ClipContent::Media(media) => {
                        if let Some(source) = self.file(*media, run[0]) {
                            let phrases = self.phrases(*media, source, run, transcripts);
                            lines.extend(phrases.filter_map(|line| placed(run, line)));
                        }
                    }
                    ClipContent::Compound(compound) => {
                        let inside = match compounds.get(compound) {
                            Some(known) => known.clone(),
                            None => {
                                let inside = self.plan.compound(*compound);
                                // Клип не бывает вложен сам в себя, поэтому спуск заканчивается.
                                let inside = inside
                                    .map(|inside| self.lines_in(inside, transcripts, compounds))
                                    .unwrap_or_default();
                                // Вырезанное внутри возвращают там же, внутри.
                                let inside = inside.iter().filter_map(TranscriptLine::heard);
                                let inside: Rc<[TranscriptLine]> = inside.collect();
                                compounds.insert(*compound, inside.clone());
                                inside
                            }
                        };
                        let inside = inside.iter().cloned();
                        lines.extend(inside.filter_map(|line| placed(run, line)));
                    }
                    ClipContent::Text { .. } | ClipContent::Adjustment => {}
                }
            }
        }
        lines.sort_by_key(|line| (line.start, line.end));
        lines
    }

    /// Фразы файла, которые задевают куски `run` или вырезанное между ними, уже исправленные.
    fn phrases<'t>(
        &'t self,
        media: MediaId,
        source: &'t Path,
        run: &[&PlaybackClip],
        transcripts: &'t Transcripts,
    ) -> impl Iterator<Item = TranscriptLine> + 't {
        let (first, last) = (run[0].source_range(), run[run.len() - 1].source_range());
        let range = MediaRange::new(to_media_time(first.start()), to_media_time(last.end()));
        let fixes = self.fixes.of(media);
        transcripts
            .between(source, range)
            .map(move |spoken| corrected(line_of(media, spoken), media, fixes))
    }

    /// Есть ли в монтаже слышная музыка, пусть и внутри составных клипов.
    pub(crate) fn has_music(&self) -> bool {
        let tracks = self
            .plan
            .every_montage()
            .flat_map(|montage| montage.audio().tracks());
        tracks
            .filter(|track| track.contributes_to_output() && !track.clips().is_empty())
            .any(|track| self.is_music(track))
    }

    fn is_music(&self, track: &PlaybackTrack) -> bool {
        self.automation.role(track.id()) == Some(SoundRole::Music)
    }

    fn speaking_tracks<'m>(
        &self,
        montage: &'m MontagePlan,
    ) -> impl Iterator<Item = &'m PlaybackTrack> {
        montage.audio().tracks().iter().filter(|track| {
            track.kind() == TrackKind::Audio
                && track.contributes_to_output()
                && !self.is_music(track)
        })
    }

    /// Файл, из которого клип берёт звук. `None`: звука нет или файла нет на месте.
    fn file(&self, media: MediaId, clip: &PlaybackClip) -> Option<&'a Path> {
        let is_sound = clip.selected_stream().of_material() == Some(MediaKind::Audio);
        if !is_sound || self.offline.contains(&media) {
            return None;
        }
        let path = self.sources.get(&media)?.resolved().asset_path()?;
        Some(Path::new(path.as_str()))
    }
}

/// Насколько клип далёк от момента; звучащий в этот момент — ближе всех.
fn distance(clip: &PlaybackClip, at: Time) -> i64 {
    let timeline = clip.timeline();
    let before = timeline.start().ticks() - at.ticks();
    let after = at.ticks() - timeline.end().ticks();
    before.max(after).max(0)
}

/// Клипы дорожки, которые слышно. Стоп-кадр молчит.
fn speaking(track: &PlaybackTrack) -> impl Iterator<Item = &PlaybackClip> {
    let speaks = |clip: &&PlaybackClip| clip.enabled() && clip.motion() != ClipMotion::Hold;
    track.clips().iter().filter(speaks)
}

/// Фраза на своём месте в файле.
fn line_of(media: MediaId, spoken: &Spoken) -> TranscriptLine {
    let words = spoken.words.iter().flatten().map(|word| {
        let (start, end) = (to_project_time(word.start), to_project_time(word.end));
        TranscriptWord {
            start,
            end,
            text: word.text.clone(),
            said: SaidAt { media, start, end },
            cut: None,
        }
    });
    TranscriptLine {
        start: to_project_time(spoken.start),
        end: to_project_time(spoken.end),
        text: spoken.text.clone(),
        is_doubtful: spoken.is_doubtful,
        words: words.collect(),
    }
}

/// Ставит исправления на место распознанных слов. Фраза без времени слов остаётся как есть.
fn corrected(mut line: TranscriptLine, media: MediaId, fixes: &[SpeechFix]) -> TranscriptLine {
    let first = fixes.partition_point(|fix| fix.end() <= line.start);
    let near = fixes[first..].iter();
    for fix in near.take_while(|fix| fix.start() < line.end) {
        let is_fixed = |word: &TranscriptWord| fix.covers(word.start, word.end);
        let Some(from) = line.words.iter().position(is_fixed) else {
            continue;
        };
        let to = from
            + line.words[from..]
                .iter()
                .take_while(|word| is_fixed(word))
                .count();
        let old = line.words[from].text.start..line.words[to - 1].text.end;
        let words = fix.words().map(|(text, start, end)| TranscriptWord {
            start,
            end,
            text: old.start + text.start..old.start + text.end,
            said: SaidAt { media, start, end },
            cut: None,
        });
        let words: Vec<_> = words.collect();
        for word in &mut line.words[to..] {
            let moved = |place: usize| place - old.len() + fix.text().len();
            word.text = moved(word.text.start)..moved(word.text.end);
        }
        line.text.replace_range(old, fix.text());
        line.words.splice(from..to, words);
    }
    line
}

/// Переносит фразу материала на монтаж, где от материала остались куски `run`. Слово достаётся
/// куску, в котором лежит его середина, а вырезанное встаёт на шов. `None` — этой фразы здесь
/// нет. Пока места слов неизвестны, фраза достаётся куску целиком.
fn placed(run: &[&PlaybackClip], line: TranscriptLine) -> Option<TranscriptLine> {
    if line.words.is_empty() {
        let clip = clip_with(run, line.start, line.end)?;
        let (start, end) = on_timeline(clip, line.start, line.end);
        return Some(TranscriptLine { start, end, ..line });
    }
    let place = |word: &TranscriptWord| {
        if let Some(clip) = clip_with(run, word.start, word.end) {
            let (start, end) = on_timeline(clip, word.start, word.end);
            return Some(TranscriptWord {
                start,
                end,
                ..word.clone()
            });
        }
        cut_out(run, word)
    };
    let mut words: Vec<TranscriptWord> = line.words.iter().filter_map(place).collect();
    let (first, last) = (words.first()?, words.last()?);
    let shown = first.text.start..last.text.end;
    let text = line.text.get(shown.clone())?.trim_end().to_owned();
    for word in &mut words {
        word.text = word.text.start - shown.start..word.text.end - shown.start;
    }
    // Вырезанное длины не имеет, поэтому края фразы — это края того, что слышно.
    let heard = words.iter().filter(|word| word.cut.is_none());
    let start = heard.clone().map(|word| word.start).min();
    let end = heard.map(|word| word.end).max();
    let seam = words[0].start;
    Some(TranscriptLine {
        start: start.unwrap_or(seam),
        end: end.unwrap_or(seam),
        text,
        is_doubtful: line.is_doubtful,
        words,
    })
}

/// Кусок, в котором лежит середина отрезка материала.
fn clip_with<'c>(run: &[&'c PlaybackClip], start: Time, end: Time) -> Option<&'c PlaybackClip> {
    let middle = middle(start, end);
    let mut clips = run.iter().copied();
    clips.find(|clip| {
        let material = clip.source_range();
        material.start() <= middle && middle < material.end()
    })
}

fn middle(start: Time, end: Time) -> Time {
    Time::from_ticks(start.ticks().midpoint(end.ticks()))
}

fn on_timeline(clip: &PlaybackClip, start: Time, end: Time) -> (Time, Time) {
    let (material, timeline) = (clip.source_range(), clip.timeline());
    let place =
        |source: Time| clip.timeline_time_of(source.clamp(material.start(), material.end()));
    // У обратного хода конец фразы звучит раньше её начала.
    let (one, other) = (place(start), place(end));
    let start = one.min(other).max(timeline.start());
    (start, one.max(other).min(timeline.end()))
}

/// Слово, вырезанное между двумя кусками.
fn cut_out(run: &[&PlaybackClip], word: &TranscriptWord) -> Option<TranscriptWord> {
    let middle = middle(word.start, word.end);
    let pair = run.windows(2).find(|pair| {
        pair[0].source_range().end() <= middle && middle < pair[1].source_range().start()
    })?;
    let (before, next) = (pair[0], pair[1]);
    let missing = before.source_range().end()..next.source_range().start();
    let after_seam = |source: Time| {
        let source = source.clamp(missing.start, missing.end);
        before.speed().length_between(missing.start, source)
    };
    let seam = before.timeline().end();
    Some(TranscriptWord {
        start: seam,
        end: seam,
        cut: Some(CutPlace {
            before: before.id(),
            from: after_seam(word.start),
            to: after_seam(word.end),
        }),
        ..word.clone()
    })
}

#[cfg(test)]
mod tests;
