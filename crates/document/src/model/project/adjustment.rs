//! Корректирующий слой: клип без своей картинки и звука. Его эффекты меняют всё, что
//! лежит под ним, пока он длится.
//!
//! Слой живёт на обычной дорожке: для картинки — на видеодорожке, для звука — на звуковой.
//! На главной видеодорожке ему не место: под ней ничего нет.

use super::{
    Clip, ClipContent, ClipOpError, ClipSpec, InsertedMedia, MediaPlace, NewTrackPlace, Project,
    Seating, Track,
};
use crate::model::creative::EffectKind;
use crate::model::effects::EffectTarget;
use crate::model::ids::TrackId;
use crate::model::media::MediaKind;
use crate::model::time::{Time, TimeRange};

impl ClipSpec {
    /// Слой без эффектов; `stream` говорит, что он меняет — картинку или звук.
    fn adjustment(name: &str, stream: MediaKind, timeline: TimeRange) -> Self {
        Self {
            name: name.to_owned(),
            content: ClipContent::Adjustment,
            text_presentation: None,
            stream,
            timeline,
            source_start: Time::ZERO,
            speed: super::Speed::NORMAL,
            motions: Vec::new(),
            style: None,
            physics: None,
        }
    }

    pub(super) const fn is_adjustment(&self) -> bool {
        matches!(self.content, ClipContent::Adjustment)
    }
}

impl Clip {
    pub fn is_adjustment(&self) -> bool {
        matches!(self.content, ClipContent::Adjustment)
    }
}

impl Track {
    /// Дорожка занята только слоями: обычные клипы сами на неё не попадают,
    /// иначе они оказались бы выше слоя и эффект прошёл бы мимо них.
    pub fn holds_only_layers(&self) -> bool {
        !self.clips.is_empty() && self.clips.iter().all(Clip::is_adjustment)
    }
}

/// Что меняет эффект: по этому выбирается вид дорожки.
pub const fn stream_of(target: EffectTarget) -> MediaKind {
    match target {
        EffectTarget::Picture => MediaKind::Video,
        EffectTarget::Sound => MediaKind::Audio,
    }
}

impl Project {
    /// Куда ляжет слой. Свободная дорожка под указателем важнее всего, иначе слой встаёт
    /// прямо над материалом этого времени, чтобы накрыть его целиком.
    pub fn layer_place(
        &self,
        stream: MediaKind,
        range: TimeRange,
        pointed: Option<TrackId>,
    ) -> Result<MediaPlace, ClipOpError> {
        let kind = Seating::of_stream(stream).home();
        let mut material = self
            .tracks()
            .iter()
            .filter(|track| track.kind() == kind)
            .flat_map(Track::clips);
        if material.all(Clip::is_adjustment) {
            return Err(ClipOpError::NothingBeneathLayer);
        }
        let main = self.main_track();
        let suits = |track: &&Track| {
            track.kind() == kind
                && !track.locked()
                && Some(track.id()) != main
                && track.is_free_at(range)
        };
        if let Some(track) = pointed.and_then(|id| self.track(id)).filter(suits) {
            return Ok(MediaPlace::Track(track.id()));
        }
        // Дорожки сверху вниз до первой занятой: нижняя из свободных стоит над материалом.
        let free = self
            .tracks()
            .iter()
            .filter(|track| track.kind() == kind)
            .take_while(|track| track.is_free_at(range))
            .filter(suits)
            .last();
        if let Some(track) = free {
            return Ok(MediaPlace::Track(track.id()));
        }
        self.tracks()
            .iter()
            .find(|track| track.kind() == kind)
            .map(|top| MediaPlace::NewTrack(NewTrackPlace::Above(top.id())))
            .ok_or(ClipOpError::NothingBeneathLayer)
    }

    /// Кладёт слой с одним эффектом. Место подбирает [`Self::layer_place`].
    pub(crate) fn insert_effect_layer(
        &mut self,
        effect: EffectKind,
        range: TimeRange,
        place: MediaPlace,
    ) -> Result<InsertedMedia, ClipOpError> {
        let stream = stream_of(effect.target().unwrap_or(EffectTarget::Picture));
        let spec = ClipSpec::adjustment(effect.label(), stream, range);
        let inserted = self.insert_media(spec, place)?;
        self.add_clip_effect(inserted.main.clip, effect)?;
        Ok(inserted)
    }
}
