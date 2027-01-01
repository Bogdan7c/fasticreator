//! Чьи голоса велено вычистить и какие минуты их файлов для этого нужны.
//!
//! Спрашивают об этом после каждой правки, поэтому отвечает сам документ: ни плана показа, ни описания монтажа ради этого не собирают. Проверка ниже сверяет ответ с
//! тем, что попросит описание монтажа.
use crate::{
    model::{
        creative::Transition,
        ids::ClipId,
        media::MediaKind,
        project::{Clip, ClipContent, ClipMotion, Project, SequenceId, Track},
        time::Time,
    },
    timeline::{sound_channels, to_media_time},
};
use media_engine::{
    cleaning::minutes_heard,
    timeline::{VoiceFile, VoiceShelf},
};
use std::{collections::HashSet, path::PathBuf};

/// Голос одного файла, каким его слышит монтаж.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Voice {
    pub source: PathBuf,
    /// Сколько каналов у монтажа: сведение каналов меняет громкость, и чистят уже сведённое.
    pub channels: u16,
    /// Которое это содержимое файла: на том же месте мог лечь другой.
    pub revision: u64,
}

impl Voice {
    /// Он же и полка, на которую кладут чистое.
    pub fn on(&self, shelf: &VoiceShelf) -> VoiceFile {
        VoiceFile {
            source: self.source.clone(),
            channels: self.channels,
            shelf: shelf.clone(),
        }
    }
}

/// Что вычистить, чтобы клип зазвучал чисто.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceToClean {
    pub clip: ClipId,
    pub voice: Voice,
    /// Минуты файла: сначала те, что ближе к курсору.
    pub minutes: Vec<u64>,
}

/// Велено ли чистить голос этого клипа.
pub fn is_to_clean(clip: &Clip) -> bool {
    clip.has_own_voice() && clip.voice_care().is_cleaned()
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Сколько раз этот поток обошёл ради этого документ. Проверкам: под каждым кадром обходить его нельзя.
    pub static SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Всё, что велено вычистить в документе. Первым идёт то, что ближе к моменту `near`: его услышат раньше. Последними — голоса внутри графики, которую открытый
/// монтаж не показывает: её могут как раз править.
pub fn voices_to_clean(document: &Project, near: Time) -> Vec<VoiceToClean> {
    #[cfg(any(test, feature = "test-support"))]
    SEARCHES.with(|searches| searches.set(searches.get() + 1));
    // Почти всегда чистить нечего, и узнают об этом сразу.
    if !document.clips_everywhere().any(is_to_clean) {
        return Vec::new();
    }
    let mut search = Search {
        channels: sound_channels(document.settings()),
        seen: HashSet::new(),
        found: Vec::new(),
    };
    search.look_in(document, document.open_sequence(), near);
    for compound in document.compounds() {
        let inside = SequenceId::Compound(compound.id());
        search.look_in(document, inside, Time::ZERO);
    }
    search.found
}

/// То же об одном клипе открытого монтажа. `None` — чистить его не велено.
pub fn voice_to_clean(document: &Project, clip: ClipId, near: Time) -> Option<VoiceToClean> {
    let clip = document.clip(clip).filter(|clip| is_to_clean(clip))?;
    let montage = document.montage(document.open_sequence())?;
    let heard = Heard::of(clip, montage.transitions());
    voice_of(document, &heard, near, sound_channels(document.settings()))
}

struct Search {
    channels: u16,
    seen: HashSet<ClipId>,
    found: Vec<VoiceToClean>,
}

impl Search {
    fn look_in(&mut self, document: &Project, sequence: SequenceId, near: Time) {
        let Some(montage) = document.montage(sequence) else {
            return;
        };
        let tracks = montage.tracks().iter().rev();
        let clips = tracks.flat_map(Track::clips);
        // У стоп-кадра звука нет: время в нём стоит.
        let clips = clips.filter(|clip| {
            clip.stream() == MediaKind::Audio && clip.enabled() && clip.motion() != ClipMotion::Hold
        });
        let mut clips: Vec<_> = clips
            .map(|clip| Heard::of(clip, montage.transitions()))
            .collect();
        clips.sort_by_key(|heard| heard.distance(near));
        for heard in clips {
            // Один составной клип бывает показан много раз, а чистить его достаточно однажды.
            if !self.seen.insert(heard.clip.id()) {
                continue;
            }
            if let ClipContent::Compound(compound) = heard.clip.content() {
                let focus = heard.source_at(near);
                let changes = heard.clip.dressing().and(heard.clip.outside());
                let stage = changes.and_then(|_| document.stage_of(*compound));
                match changes.zip(stage) {
                    // Копия поставила внутрь своё, в том числе и другой файл.
                    Some((changes, stage)) => {
                        let changes = changes.changes_at(Time::ZERO);
                        let content = stage.dressed(&changes, heard.clip.content_length());
                        self.look_in(&content, content.open_sequence(), focus);
                    }
                    None => self.look_in(document, SequenceId::Compound(*compound), focus),
                }
            } else if is_to_clean(heard.clip) {
                let own = voice_of(document, &heard, near, self.channels);
                self.found.extend(own);
            }
        }
    }
}

/// Клип и то время, когда он слышен: переход заставляет его начаться раньше или кончиться позже.
struct Heard<'a> {
    clip: &'a Clip,
    start: Time,
    end: Time,
}

impl<'a> Heard<'a> {
    fn of(clip: &'a Clip, transitions: &[Transition]) -> Self {
        let half = |found: Option<&Transition>| {
            found.map_or(0, |transition| transition.duration().ticks() / 2)
        };
        let mut all = transitions.iter();
        let before = half(all.find(|own| own.joint().incoming() == Some(clip.id())));
        let mut all = transitions.iter();
        let after = half(all.find(|own| own.joint().outgoing() == Some(clip.id())));
        Self {
            clip,
            start: Time::from_ticks(clip.start().ticks() - before),
            end: Time::from_ticks(clip.end().ticks() + after),
        }
    }

    /// Насколько он далёк от момента; звучащий в этот момент — ближе всех.
    fn distance(&self, at: Time) -> i64 {
        let before = self.start.ticks() - at.ticks();
        let after = at.ticks() - self.end.ticks();
        before.max(after).max(0)
    }

    /// Какое место материала слышно ближе всего к моменту.
    fn source_at(&self, at: Time) -> Time {
        self.clip.source_time_at(at.clamp(self.start, self.end))
    }
}

/// `None` — у источника нет файла.
fn voice_of(
    document: &Project,
    heard: &Heard<'_>,
    near: Time,
    channels: u16,
) -> Option<VoiceToClean> {
    let source = document.media_source(heard.clip.media_source()?)?;
    let ends = [heard.start, heard.end].map(|at| to_media_time(heard.clip.source_time_at(at)));
    Some(VoiceToClean {
        clip: heard.clip.id(),
        voice: Voice {
            source: source.asset_path()?.into(),
            channels,
            revision: source.content_key().revision().value(),
        },
        minutes: minutes_heard(ends, to_media_time(heard.source_at(near))),
    })
}
