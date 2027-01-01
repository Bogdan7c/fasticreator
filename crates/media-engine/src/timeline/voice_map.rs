//! Где в монтаже звучат голоса, которые велено чистить.
//!
//! Спрашивают об этом под каждым кадром, а клипов в монтаже бывают тысячи. Поэтому отрезки собирают один раз, вместе с самим монтажом, и дальше смотрят только на те, что рядом с
//! плейхедом.
use super::{Material, MediaSegment, Timeline};
use crate::time::{MediaRange, MediaTime};
use std::{collections::HashMap, sync::Arc};

/// Указатель звучащих голосов одного монтажа. Копия дешёвая не бывает: держат его вместе с монтажом, для которого он собран.
#[derive(Clone, Debug, Default)]
pub struct VoiceMap {
    /// По возрастанию начала.
    spans: Vec<Span>,
    /// Длина самого длинного: звучащее сейчас не могло начаться раньше, чем на столько.
    longest: MediaTime,
}

#[derive(Clone, Debug)]
struct Span {
    range: MediaRange,
    what: Sounding,
}

#[derive(Clone, Debug)]
enum Sounding {
    /// Номер клипа.
    Voice(u64),
    /// Составной клип, внутри которого есть голоса.
    Inside {
        segment: MediaSegment,
        map: Arc<VoiceMap>,
    },
}

/// Уже собранные указатели вложенных монтажей: один составной клип бывает показан много раз.
type Known = HashMap<*const Timeline, Arc<VoiceMap>>;

impl VoiceMap {
    pub fn of(timeline: &Timeline) -> Self {
        Self::gather(timeline, &mut Known::new())
    }

    fn gather(timeline: &Timeline, known: &mut Known) -> Self {
        let mut spans = Vec::new();
        for clip in &timeline.audio_clips {
            let what = match (&clip.segment.material, &clip.cleaning) {
                (Material::Montage(inner), _) => {
                    let place = Arc::as_ptr(inner);
                    let map = match known.get(&place) {
                        Some(map) => Arc::clone(map),
                        None => {
                            let map = Arc::new(Self::gather(inner, known));
                            known.insert(place, Arc::clone(&map));
                            map
                        }
                    };
                    if map.is_empty() {
                        continue;
                    }
                    Sounding::Inside {
                        segment: clip.segment.clone(),
                        map,
                    }
                }
                (Material::File(_), Some(_)) => Sounding::Voice(clip.id),
                (Material::File(_), None) | (Material::Silence, _) => continue,
            };
            spans.push(Span {
                range: clip.range,
                what,
            });
        }
        spans.sort_by_key(|span| span.range.start);
        let longest = spans.iter().map(|span| span.range.duration()).max();
        Self {
            spans,
            longest: longest.unwrap_or(MediaTime::ZERO),
        }
    }

    /// Не велено чистить ничего.
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Клипы, чьи голоса велено чистить и которые звучат в этот момент, вместе с теми, что внутри составных.
    ///
    /// Голос во всю длину монтажа заставляет посмотреть и на все, что начались раньше. Дерева отрезков ради этого нет: три тысячи коротких под таким стоят три микросекунды на
    /// кадр (измерено 31.12.2026).
    pub fn at(&self, at: MediaTime) -> Vec<u64> {
        let begun = self.spans.partition_point(|span| span.range.start <= at);
        let near = self.spans[..begun].iter().rev();
        // Кто начался раньше самого длинного, тот уже отзвучал.
        let near = near.take_while(|span| span.range.start.saturating_add(self.longest) > at);
        let mut voices = Vec::new();
        for span in near {
            #[cfg(test)]
            tests::LOOKED.with(|looked| looked.set(looked.get() + 1));
            if !span.range.contains(at) {
                continue;
            }
            match &span.what {
                Sounding::Voice(clip) => voices.push(*clip),
                Sounding::Inside { segment, map } => {
                    let passed = at.saturating_sub(span.range.start);
                    voices.extend(map.at(segment.source_time(passed)));
                }
            }
        }
        voices
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{test_support::*, timeline::*};

    thread_local! {
        /// Сколько отрезков перебрали, отвечая, чьи голоса звучат.
        pub(super) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn cleaned(id: u64, start: f64, end: f64) -> AudioClip {
        let mut clip = audio_clip(id, "voice.wav".into(), start, end, 0.0);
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

    /// Спрашивают об этом под каждым кадром. Клипов в монтаже могут быть тысячи, а перебирают только те, что звучат рядом.
    #[test]
    fn voices_of_a_moment_are_found_without_looking_at_every_clip() {
        let mut clips: Vec<_> = (0..5000)
            .map(|index| {
                let start = f64::from(index) * 2.0;
                cleaned(index as u64, start, start + 2.0)
            })
            .collect();
        clips.extend((0..5000).map(|index| {
            let start = f64::from(index) * 2.0;
            audio_clip(
                10_000 + index as u64,
                "music.wav".into(),
                start,
                start + 2.0,
                0.0,
            )
        }));
        let map = VoiceMap::of(&with_clips(clips));
        LOOKED.set(0);
        for at in [1.0, 4_001.0, 9_999.0] {
            assert_eq!(map.at(seconds(at)), [(at / 2.0) as u64]);
        }
        assert!(LOOKED.get() < 10, "перебрали {}", LOOKED.get());
    }

    /// Длинный голос под короткими не теряется, составной клип отвечает за своё время, а немой монтаж пуст.
    #[test]
    fn long_and_nested_voices_are_heard_in_their_time() {
        let inner = Arc::new(with_clips(vec![cleaned(5, 2.0, 4.0)]));
        let silent = Arc::new(with_clips(vec![audio_clip(
            6,
            "music.wav".into(),
            0.0,
            9.0,
            0.0,
        )]));
        let nested = |id, start, inside: &Arc<Timeline>| {
            let mut clip = audio_clip(id, "unused".into(), start, start + 10.0, 0.0);
            clip.segment.material = Material::Montage(inside.clone());
            clip
        };
        let map = VoiceMap::of(&with_clips(vec![
            cleaned(1, 0.0, 100.0),
            cleaned(2, 50.0, 51.0),
            nested(3, 60.0, &inner),
            nested(4, 80.0, &silent),
            cleaned(7, 200.0, 201.0),
        ]));
        let at = |moment| {
            let mut voices = map.at(seconds(moment));
            voices.sort_unstable();
            voices
        };
        assert_eq!(at(50.5), [1, 2]);
        assert_eq!(at(61.0), [1]);
        assert_eq!(at(63.0), [1, 5]);
        assert_eq!(at(81.0), [1]);
        assert!(at(100.0).is_empty());
        assert_eq!(at(200.5), [7]);
        assert!(VoiceMap::of(&silent).is_empty());
    }
}
