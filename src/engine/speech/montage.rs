//! Речь монтажа: какие места файлов нужны текстом и куда каждая фраза попадает на таймлайне.
use crate::engine::{
    automation::SoundAutomation,
    plan::{MontagePlan, PlaybackPlan, PlaybackSource, PlaybackTrack, track::PlaybackClip},
    to_media_time, to_project_time,
};
use crate::model::{
    ids::{ClipId, CompoundId, MediaId},
    media::MediaKind,
    project::{ClipContent, ClipMotion, TrackKind},
    sound_care::SoundRole,
    time::Time,
};
use crate::state::transcript::{TranscriptLine, TranscriptWord};
use media_engine::{
    time::MediaRange,
    transcript::{SpeechNeed, Transcripts},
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
}

impl<'a> SpokenMontage<'a> {
    pub(crate) fn new(
        plan: &'a PlaybackPlan,
        automation: &'a SoundAutomation,
        offline: &'a HashSet<MediaId>,
    ) -> Self {
        let sources = plan.sources().iter();
        Self {
            plan,
            automation,
            offline,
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
        let mut clips: Vec<_> = self.speaking_clips(montage).collect();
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
        for clip in self.speaking_clips(montage) {
            match clip.content() {
                ClipContent::Media(media) => {
                    if let Some(source) = self.file(*media, clip) {
                        lines.extend(lines_of_file(clip, source, transcripts));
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
                            let inside: Rc<[TranscriptLine]> = inside.into();
                            compounds.insert(*compound, inside.clone());
                            inside
                        }
                    };
                    lines.extend(inside.iter().filter_map(|line| shown(clip, line.clone())));
                }
                ClipContent::Text { .. } | ClipContent::Adjustment => {}
            }
        }
        lines.sort_by_key(|line| (line.start, line.end));
        lines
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

    fn speaking_clips<'m>(
        &self,
        montage: &'m MontagePlan,
    ) -> impl Iterator<Item = &'m PlaybackClip> {
        let tracks = montage.audio().tracks().iter().filter(|track| {
            track.kind() == TrackKind::Audio
                && track.contributes_to_output()
                && !self.is_music(track)
        });
        // Стоп-кадр молчит.
        let speaks = |clip: &&PlaybackClip| clip.enabled() && clip.motion() != ClipMotion::Hold;
        tracks.flat_map(move |track| track.clips().iter().filter(speaks))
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

fn lines_of_file(
    clip: &PlaybackClip,
    source: &Path,
    transcripts: &Transcripts,
) -> Vec<TranscriptLine> {
    let material = clip.source_range();
    let range = MediaRange::new(
        to_media_time(material.start()),
        to_media_time(material.end()),
    );
    let phrases = transcripts
        .between(source, range)
        .map(|spoken| TranscriptLine {
            start: to_project_time(spoken.start),
            end: to_project_time(spoken.end),
            text: spoken.text.clone(),
            is_doubtful: spoken.is_doubtful,
            words: spoken
                .words
                .iter()
                .flatten()
                .map(|word| TranscriptWord {
                    start: to_project_time(word.start),
                    end: to_project_time(word.end),
                    text: word.text.clone(),
                })
                .collect(),
        });
    phrases.filter_map(|line| shown(clip, line)).collect()
}

/// Переносит фразу материала на место клипа.
///
/// Фраза достаётся клипу, в котором лежит её середина. Поэтому разрезанная посреди фразы запись
/// не повторяет её в обеих половинах.
fn shown(clip: &PlaybackClip, line: TranscriptLine) -> Option<TranscriptLine> {
    let material = clip.source_range();
    let middle = Time::from_ticks(line.start.ticks().midpoint(line.end.ticks()));
    if middle < material.start() || middle >= material.end() {
        return None;
    }
    let on_timeline =
        |source: Time| clip.timeline_time_of(source.clamp(material.start(), material.end()));
    let timeline = clip.timeline();
    let place = |start: Time, end: Time| {
        // У обратного хода конец фразы звучит раньше её начала.
        let (one, other) = (on_timeline(start), on_timeline(end));
        let start = one.min(other).max(timeline.start());
        (start, one.max(other).min(timeline.end()))
    };
    let (start, end) = place(line.start, line.end);
    let words = line.words.into_iter().map(|word| {
        let (start, end) = place(word.start, word.end);
        TranscriptWord { start, end, ..word }
    });
    Some(TranscriptLine {
        start,
        end,
        words: words.collect(),
        ..line
    })
}

#[cfg(test)]
mod tests;
