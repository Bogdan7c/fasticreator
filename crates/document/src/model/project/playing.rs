//! Клипы, которые звучат сами: инструменты, ноты и удары на монтаже.
//!
//! Клип — окно в паттерн. Начало паттерна стоит на шкале материала в [`Performance::ORIGIN`], а окно задают те же края и
//! скорость, что и у файла, поэтому подрезка, разрез и сдвиг материала ноты не трогают. Половины разрезанного клипа смотрят
//! в один паттерн и звучат одним инструментом; у копии клипа и то и другое своё.
mod edits;
mod placing;
mod print;

use super::{Clip, ClipContent, ClipOpError, ClipSpec, Project, SequenceId, Speed, Track};
use crate::model::{
    band::{Band, CopiedMusic},
    ids::{ClipId, InstrumentId, NoteId, PatternId},
    instrument::Instruments,
    keyframe::KeyframeError,
    media::MediaKind,
    music::Music,
    pattern::Patterns,
    performance::Performance,
    time::TimeRange,
};
pub use edits::{
    InstrumentEdit, InstrumentPlace, MusicEdit, NewPlay, NoteChange, NoteEdit, PatternEdit,
    PerformanceEdit, PlacedInstrument,
};
pub use placing::{Placing, PlayedNote};
pub use print::PlayedKey;
use property::Id;
use std::{collections::BTreeSet, sync::Arc};

impl ClipSpec {
    /// Описывает клип с инструментом.
    pub fn instrument(name: &str, performance: Performance, timeline: TimeRange) -> Self {
        Self {
            name: name.to_owned(),
            content: ClipContent::Instrument(Box::new(performance)),
            text_presentation: None,
            stream: MediaKind::Audio,
            timeline,
            source_start: Performance::ORIGIN,
            speed: Speed::NORMAL,
            motions: Vec::new(),
            style: None,
            physics: None,
        }
    }
}

impl Clip {
    /// Что клип играет. `None` — сам он не звучит.
    pub fn performance(&self) -> Option<&Performance> {
        match self.content() {
            ClipContent::Instrument(performance) => Some(performance),
            _ => None,
        }
    }

    pub(super) fn performance_mut(&mut self) -> Option<&mut Performance> {
        self.performance()?;
        match &mut self.content {
            ClipContent::Instrument(performance) => Some(performance),
            _ => None,
        }
    }

    pub(super) fn keyed_performance(&mut self) -> Result<&mut Performance, KeyframeError> {
        self.performance_mut()
            .ok_or(KeyframeError::ParameterNotAnimated)
    }
}

impl Project {
    pub const fn instruments(&self) -> &Instruments {
        &self.band.instruments
    }

    pub const fn patterns(&self) -> &Patterns {
        &self.band.patterns
    }

    /// Инструменты и паттерны одним набором.
    pub const fn band(&self) -> &Band {
        &self.band
    }

    pub fn music(&self) -> &Music {
        &self.music
    }

    /// Тот же проект под другую музыку: с картой из нескольких темпов команда не приходит.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_music(mut self, music: Music) -> Self {
        self.music = Arc::new(music);
        self
    }

    /// Всё, что играют клипы, во всех монтажах и видах графики.
    fn performances(&self) -> impl Iterator<Item = &Performance> {
        let montages = self
            .sequences()
            .flat_map(|(_, montage)| montage.asking_clips());
        montages
            .chain(self.look_clips())
            .filter_map(Clip::performance)
    }

    /// Отдаёт каждому клипу его инструмент, каким тот стал: по нему клип отвечает о своих ручках.
    pub(super) fn tie_instruments(&mut self) {
        let instruments = self.band.instruments.clone();
        let is_stale = |clip: &Clip| {
            let performance = clip.performance();
            performance.is_some_and(|own| !own.is_found(instruments.get(own.instrument())))
        };
        let find = |clip: &mut Clip| {
            if let Some(performance) = clip.performance_mut() {
                let found = instruments.get(performance.instrument()).cloned();
                performance.find(found);
            }
        };
        let montages = self.sequences().flat_map(|(sequence, montage)| {
            let stale = montage.asking_clips().filter(|clip| is_stale(clip));
            stale.map(move |clip| (sequence, clip.id()))
        });
        let stale: Vec<(SequenceId, ClipId)> = montages.collect();
        for (sequence, clip) in stale {
            if let Some(clip) = self.clip_in_mut(sequence, clip) {
                find(clip);
            }
        }
        self.look_clips_where(is_stale).for_each(find);
    }

    /// Отдаёт скопированным клипам их собственные инструменты и ноты: правка копии оригинала не меняет. `copied` помнит, что
    /// уже скопировано, — половины одного клипа и в копии играют вместе.
    pub(super) fn give_own_music<'a>(
        &mut self,
        clips: impl IntoIterator<Item = &'a mut Clip>,
        source: &Band,
        copied: &mut CopiedMusic,
    ) {
        for clip in clips {
            if let Some(performance) = clip.performance_mut() {
                self.band
                    .give_copy(performance, source, copied, &mut self.ids);
            }
        }
    }

    /// Убирает инструменты и паттерны, которых не играет больше ни один клип.
    pub(crate) fn drop_unplayed(&mut self) {
        if self.band.is_empty() {
            return;
        }
        let mut band = self.band.clone();
        band.keep_played(self.performances());
        if !band.is_same(&self.band) {
            self.band = band;
        }
    }

    /// Заносит в проект инструмент, который правка поменяла через клип: постоянные ручки у них общие.
    pub(super) fn adopt_instrument(&mut self, clip: &Clip) -> bool {
        let Some(performance) = clip.performance() else {
            return false;
        };
        let (id, Some(found)) = (performance.instrument(), performance.found()) else {
            return false;
        };
        let known = self.band.instruments.get(id);
        let is_other = known.is_some_and(|known| !Arc::ptr_eq(known, found) && known != found);
        if is_other {
            self.band.instruments.put(id, found.clone());
        }
        is_other
    }

    /// Инструмент, паттерн и клипы, которые их играют, менять можно: ни один из них не лежит на запертой дорожке.
    fn ensure_unlocked(&self, plays: impl Fn(&Performance) -> bool) -> Result<(), ClipOpError> {
        let montages = self.sequences().map(|(_, montage)| montage);
        let mut tracks = montages.flat_map(|montage| montage.tracks());
        let is_locked = tracks.any(|track: &Track| {
            let mut players = track.clips().iter().filter_map(Clip::performance);
            track.locked() && players.any(&plays)
        });
        if is_locked {
            return Err(ClipOpError::TrackLocked);
        }
        Ok(())
    }

    /// Паттерн, в котором лежит нота.
    pub fn pattern_of_note(&self, note: NoteId) -> Option<PatternId> {
        let mut patterns = self.patterns().iter();
        let found = patterns.find(|(_, pattern)| pattern.note(note).is_some());
        found.map(|(id, _)| id)
    }

    /// Клипы, которые звучат этим инструментом или играют этот паттерн.
    pub fn clips_playing(&self, instrument: InstrumentId) -> Vec<ClipId> {
        self.players(|performance| performance.instrument() == instrument)
    }

    /// Чего инструмент не знает: ручки, которые ему записаны, и свойства его нот. Они лежат в проекте, а в звуке их нет.
    /// Незнакомый инструмент молчит целиком, и перечислять у него нечего.
    pub fn not_understood_by(&self, instrument: InstrumentId) -> BTreeSet<Id> {
        let own = self.instruments().get(instrument);
        let Some((own, node)) = own.and_then(|own| Some((own, own.node()?))) else {
            return BTreeSet::new();
        };
        let montages = self
            .sequences()
            .flat_map(|(_, montage)| montage.asking_clips());
        let players = montages.filter_map(Clip::performance);
        let players = players.filter(|played| played.instrument() == instrument);
        let knobs = own.values().keys().copied();
        let knobs = knobs.chain(players.flat_map(|played| played.keyframes().moving()));
        let known = |id: &Id| {
            node.notes()
                .is_some_and(|port| port.expression.iter().any(|it| it.id() == *id))
        };
        let parts = self.patterns().iter();
        let parts = parts.filter_map(|(_, pattern)| pattern.part(instrument));
        let named = parts.flat_map(|part| part.iter().flat_map(|(_, note)| note.expression.keys()));
        let named = named.copied().filter(|id| !known(id));
        knobs
            .filter(|id| node.knob(*id).is_none())
            .chain(named)
            .collect()
    }

    pub fn clips_with_pattern(&self, pattern: PatternId) -> Vec<ClipId> {
        self.players(|performance| performance.patterns().any(|own| own == pattern))
    }

    fn players(&self, plays: impl Fn(&Performance) -> bool) -> Vec<ClipId> {
        let montages = self
            .sequences()
            .flat_map(|(_, montage)| montage.asking_clips());
        let players = montages.filter(|clip| clip.performance().is_some_and(&plays));
        players.map(Clip::id).collect()
    }
}
