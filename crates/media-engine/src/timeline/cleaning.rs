//! Очистка голоса в описании монтажа: у какого клипа она включена и какие минуты файлов для
//! неё нужны. Самих вычислений здесь нет, ими занят [`crate::cleaning`].
use super::{AudioClip, Material, Timeline};
use crate::{
    cleaning::{Piece, pieces_between},
    time::MediaTime,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Папка, где лежит уже очищенный звук. Копия дешёвая.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VoiceShelf(Arc<Path>);

impl VoiceShelf {
    pub fn new(folder: PathBuf) -> Self {
        Self(folder.into())
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.0
    }
}

/// Голос одного файла в том виде, в каком его слышит монтаж.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VoiceFile {
    pub source: PathBuf,
    /// Сколько каналов у монтажа: сведение каналов меняет громкость, поэтому чистится именно
    /// тот звук, который прозвучал бы без очистки.
    pub channels: u16,
    pub shelf: VoiceShelf,
}

/// Очистка голоса клипа.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceCleaning {
    pub voice: VoiceFile,
    /// Доля чистого звука, от нуля до единицы. Остальное — исходный.
    pub strength: f32,
}

/// Что надо очистить, чтобы клип зазвучал чисто.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceNeed {
    pub clip: u64,
    pub voice: VoiceFile,
    /// Нужные куски файла: сначала те, что ближе к курсору.
    pub(crate) pieces: Vec<Piece>,
}

/// Скорость и склейки заглядывают чуть дальше краёв клипа.
const MARGIN: MediaTime = MediaTime::from_ticks(crate::time::TICKS_PER_SECOND / 2);

impl Timeline {
    /// Всё, что надо очистить для этого монтажа, вместе с составными клипами. Первым идёт то,
    /// что ближе к моменту `near`: его услышат раньше.
    pub fn voices_to_clean(&self, near: MediaTime) -> Vec<VoiceNeed> {
        let mut needs = Vec::new();
        self.collect_voices(near, &mut HashSet::new(), &mut needs);
        needs
    }

    /// Клипы с очисткой голоса, которые звучат в момент `at`, вместе с теми, что внутри составных.
    pub fn voices_at(&self, at: MediaTime) -> Vec<u64> {
        let mut voices = Vec::new();
        let sounding = |clip: &&AudioClip| clip.range.contains(at);
        for clip in self.audio_clips.iter().filter(sounding) {
            let passed = at.saturating_sub(clip.range.start);
            match (&clip.segment.material, &clip.cleaning) {
                (Material::Montage(inner), _) => {
                    voices.extend(inner.voices_at(clip.segment.source_time(passed)));
                }
                (Material::File(_), Some(_)) => voices.push(clip.id),
                (Material::File(_), None) | (Material::Silence, _) => {}
            }
        }
        voices
    }

    fn collect_voices(&self, near: MediaTime, seen: &mut HashSet<u64>, needs: &mut Vec<VoiceNeed>) {
        let mut clips: Vec<_> = self.audio_clips.iter().collect();
        clips.sort_by_key(|clip| distance(clip, near));
        for clip in clips {
            // Один составной клип бывает показан много раз, а чистить его достаточно однажды.
            if !seen.insert(clip.id) {
                continue;
            }
            let inside = near.clamp(clip.range.start, clip.range.end);
            let focus = clip
                .segment
                .source_time(inside.saturating_sub(clip.range.start));
            match (&clip.segment.material, &clip.cleaning) {
                (Material::Montage(inner), _) => inner.collect_voices(focus, seen, needs),
                (Material::File(_), Some(cleaning)) => needs.push(VoiceNeed {
                    clip: clip.id,
                    voice: cleaning.voice.clone(),
                    pieces: pieces_of(clip, focus),
                }),
                (Material::File(_), None) | (Material::Silence, _) => {}
            }
        }
    }
}

/// Насколько клип далёк от момента; звучащий в этот момент — ближе всех.
fn distance(clip: &AudioClip, at: MediaTime) -> MediaTime {
    let before = clip.range.start.saturating_sub(at);
    let after = at.saturating_sub(clip.range.end);
    before.max(after).max(MediaTime::ZERO)
}

/// Куски файла, которые слышны в клипе: от `focus` к краям.
fn pieces_of(clip: &AudioClip, focus: MediaTime) -> Vec<Piece> {
    // Ход клипа направления не меняет, поэтому крайние места материала — на краях клипа.
    // В хвосте материал молчит: чистить там нечего.
    let heard = clip.range.duration().saturating_sub(clip.tail);
    let ends = [MediaTime::ZERO, heard].map(|at| clip.segment.source_time(at));
    let first = ends[0].min(ends[1]).saturating_sub(MARGIN);
    let last = ends[0].max(ends[1]).saturating_add(MARGIN);
    let mut pieces: Vec<_> = pieces_between(first, last).collect();
    let nearest = Piece::at(focus);
    pieces.sort_by_key(|piece| (piece.0.abs_diff(nearest.0), piece.0));
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{test_support::*, timeline::*};

    fn cleaned(id: u64, start: f64, end: f64, source_start: f64) -> AudioClip {
        let mut clip = audio_clip(id, "voice.wav".into(), start, end, source_start);
        clip.cleaning = Some(VoiceCleaning {
            voice: VoiceFile {
                source: "voice.wav".into(),
                channels: 2,
                shelf: VoiceShelf::new("shelf".into()),
            },
            strength: 1.0,
        });
        clip
    }

    fn with_clips(clips: Vec<AudioClip>) -> Timeline {
        let mut timeline = timeline(Vec::new());
        timeline.audio_clips = clips;
        timeline
    }

    fn asked(timeline: &Timeline, near: f64) -> Vec<(u64, Vec<u64>)> {
        let needs = timeline.voices_to_clean(seconds(near)).into_iter();
        needs
            .map(|need| {
                let pieces = need.pieces.iter().map(|piece| piece.0);
                (need.clip, pieces.collect())
            })
            .collect()
    }

    /// Чистится только слышимая часть файла, начиная с места, где стоит курсор.
    #[test]
    fn only_heard_minutes_are_asked_for_and_the_nearest_go_first() {
        let far = cleaned(1, 0.0, 30.0, 600.0);
        let near = cleaned(2, 100.0, 300.0, 130.0);
        let plain = audio_clip(3, "voice.wav".into(), 0.0, 400.0, 0.0);
        let timeline = with_clips(vec![far, near, plain]);
        // Курсор на 200-й секунде: в файле это 230-я, четвёртая минута. К первому клипу он ближе
        // со стороны конца.
        assert_eq!(
            asked(&timeline, 200.0),
            [(2, vec![3, 2, 4, 5]), (1, vec![10, 9])]
        );
        assert_eq!(asked(&timeline, 0.0)[0].0, 1);
    }

    #[test]
    fn speed_and_direction_change_the_part_of_the_file() {
        let mut fast = cleaned(1, 0.0, 60.0, 70.0);
        fast.segment.pace = steady(4);
        assert_eq!(
            asked(&with_clips(vec![fast]), 0.0),
            [(1, vec![1, 2, 3, 4, 5])]
        );
        let mut backward = cleaned(1, 0.0, 60.0, 110.0);
        backward.segment.pace = steady(-1);
        assert_eq!(asked(&with_clips(vec![backward]), 0.0), [(1, vec![1, 0])]);
    }

    #[test]
    fn compound_clips_are_searched_once() {
        let inner = Arc::new(with_clips(vec![cleaned(5, 0.0, 10.0, 0.0)]));
        let copy = |id, start| {
            let mut clip = audio_clip(id, "unused".into(), start, start + 10.0, 0.0);
            clip.segment.material = Material::Montage(inner.clone());
            clip
        };
        let timeline = with_clips(vec![copy(1, 0.0), copy(2, 10.0)]);
        assert_eq!(asked(&timeline, 0.0), [(5, vec![0])]);
    }
}
