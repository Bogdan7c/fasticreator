//! Монтаж из библиотеки одной командой: вставить, перезаписать, добавить в конец, подсоединить.
//!
//! Картинка идёт на главную дорожку или поверх неё, её звук — следом на свободную звуковую.
//! Звуковой файл всегда ложится на свободную звуковую дорожку: главной у звука нет.

use super::{
    Clip, ClipOpError, ClipSpec, GapPolicy, InsertedMedia, LinkPolicy, MediaPlace, NewTrackPlace,
    Project, Seating, Speed, Track, TrackKind,
};
use crate::model::clip_style::ClipStyle;
use crate::model::ids::{ClipId, CompoundId, MediaId, TrackId};
use crate::model::knowledge::Knowledge;
use crate::model::time::{Time, TimeRange};
use std::collections::HashMap;

/// То, что лежит в библиотеке и может встать на дорожку.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Material {
    Media(MediaId),
    Compound(CompoundId),
}

/// Как материал библиотеки входит в монтаж.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceEdit {
    /// Поверх монтажа в этой точке: ничего не сдвигается.
    Connect,
    /// Внутрь главной дорожки: всё, что правее точки, отъезжает.
    Insert,
    /// В конец главной дорожки.
    Append,
    /// На главную дорожку вместо того, что там лежит: длина монтажа не меняется.
    Overwrite,
}

impl Project {
    /// Клип, который показывает материал целиком, начиная с `start`.
    pub fn whole_clip(&self, material: Material, start: Time) -> Result<ClipSpec, ClipOpError> {
        match material {
            Material::Media(media) => {
                let source = self
                    .media_source(media)
                    .ok_or(ClipOpError::MediaSourceNotFound)?;
                let end = start
                    .checked_add(source.duration())
                    .map_err(|_| ClipOpError::TimelineOutOfRange)?;
                let range =
                    TimeRange::new(start, end).map_err(|_| ClipOpError::TimelineOutOfRange)?;
                let name = source.name();
                let spec = ClipSpec::media(name, media, range, Time::ZERO, Speed::NORMAL);
                Ok(spec.with_stream(source.kind()))
            }
            Material::Compound(id) => {
                let compound = self.compound(id).ok_or(ClipOpError::CompoundNotFound)?;
                let spec = ClipSpec::compound(compound, start);
                let mut spec = spec.ok_or(ClipOpError::TimelineOutOfRange)?;
                // Рисунок из файла вертится и растёт вокруг своей середины, а не середины кадра.
                if let Some(area) = self.drawing_area(id) {
                    spec.style = Some(Box::new(ClipStyle {
                        pivot: area.center,
                        ..ClipStyle::default()
                    }));
                }
                Ok(spec)
            }
        }
    }

    /// Ставит материал целиком. `at` не важен для [`SourceEdit::Append`].
    pub(crate) fn place_material(
        &mut self,
        material: Material,
        edit: SourceEdit,
        at: Time,
        links: LinkPolicy,
        knowledge: &Knowledge,
    ) -> Result<InsertedMedia, ClipOpError> {
        let whole = self.whole_clip(material, Time::ZERO)?;
        let (kind, duration) = (whole.stream(), whole.timeline.duration());
        let spec_at = |start: Time| {
            let end = start
                .checked_add(duration)
                .map_err(|_| ClipOpError::TimelineOutOfRange)?;
            let range = TimeRange::new(start, end).map_err(|_| ClipOpError::TimelineOutOfRange)?;
            Ok(ClipSpec {
                timeline: range,
                ..whole.clone()
            })
        };
        let home = match Seating::of_stream(kind).home() {
            TrackKind::Audio => self.audio_home(),
            TrackKind::Video | TrackKind::Text => self.main_track(),
        };
        // Пустому монтажу сдвигать и перекрывать нечего: первый клип заводит дорожку сам.
        let Some(home) = home else {
            let start = match edit {
                SourceEdit::Append => Time::ZERO,
                SourceEdit::Connect | SourceEdit::Insert | SourceEdit::Overwrite => at,
            };
            return self.connect_clip(spec_at(start)?);
        };
        if edit == SourceEdit::Append {
            // Звуки одной дорожки накладываются: последним кончается не всегда последний.
            let clips = self.track(home).into_iter().flat_map(Track::clips);
            let spec = spec_at(clips.map(Clip::end).max().unwrap_or(Time::ZERO))?;
            return self.insert_media(spec, MediaPlace::Track(home));
        }
        let spec = spec_at(at)?;
        if self.main_track() != Some(home) {
            return self.connect_clip(spec);
        }
        let transitions = self.remembered_transitions();
        match edit {
            SourceEdit::Connect | SourceEdit::Append => return self.connect_clip(spec),
            SourceEdit::Insert => self.open_space(home, at, duration, links)?,
            SourceEdit::Overwrite => self.clear_range(home, spec.timeline, links, knowledge)?,
        }
        let inserted = self.insert_media(spec, MediaPlace::Track(home))?;
        self.revive_transitions(&transitions);
        Ok(inserted)
    }

    /// Ставит клип поверх всего, что есть в его время: картинка не прячется под чужой.
    /// Звук ищет свободную звуковую дорожку.
    pub(crate) fn connect_clip(&mut self, spec: ClipSpec) -> Result<InsertedMedia, ClipOpError> {
        let kind = self.seating_of_spec(&spec)?.home();
        let place = self.free_place(kind, spec.timeline);
        self.insert_media(spec, place)
    }

    /// Дорожка, на которой клип никого не закроет и сам не спрячется; нет такой — новая.
    pub(super) fn free_place(&self, kind: TrackKind, range: TimeRange) -> MediaPlace {
        match kind {
            TrackKind::Audio => self.free_audio_track(range),
            TrackKind::Video | TrackKind::Text => self.free_track_on_top(kind, range),
        }
        .map_or_else(
            || MediaPlace::NewTrack(self.place_for_new_track(kind)),
            MediaPlace::Track,
        )
    }

    /// Место новой дорожки: титры выше всего, видео выше прочего видео, звук внизу.
    pub fn place_for_new_track(&self, kind: TrackKind) -> NewTrackPlace {
        let below_it = match kind {
            TrackKind::Text => self.tracks().first().map(Track::id),
            TrackKind::Video => self.first_track(&[TrackKind::Video, TrackKind::Audio]),
            TrackKind::Audio => None,
        };
        below_it.map_or(NewTrackPlace::Bottom, NewTrackPlace::Above)
    }

    /// Самая нижняя дорожка вида `kind`, которая в это время выше любой занятой картинкой.
    fn free_track_on_top(&self, kind: TrackKind, range: TimeRange) -> Option<TrackId> {
        let main = self.main_track();
        self.tracks()
            .iter()
            .take_while(|track| match (kind, track.kind()) {
                // Звук ничего не закрывает, а титры лежат выше видео намеренно.
                (_, TrackKind::Audio) | (TrackKind::Video, TrackKind::Text) => true,
                _ => track.is_free_at(range),
            })
            .filter(|track| track.kind() == kind && !track.locked() && Some(track.id()) != main)
            .filter(|track| !track.holds_only_layers())
            .last()
            .map(Track::id)
    }

    /// Дорожка, в конец которой встаёт звуковой файл: первая незапертая. Если заперты все,
    /// отдаёт первую — вставка объяснит отказ.
    fn audio_home(&self) -> Option<TrackId> {
        let mut audio = self
            .tracks()
            .iter()
            .filter(|track| track.kind() == TrackKind::Audio);
        audio
            .clone()
            .find(|track| !track.locked() && !track.holds_only_layers())
            .or_else(|| audio.next())
            .map(Track::id)
    }

    fn first_track(&self, kinds: &[TrackKind]) -> Option<TrackId> {
        let mut tracks = self.tracks().iter();
        tracks
            .find(|track| kinds.contains(&track.kind()))
            .map(Track::id)
    }

    /// Раздвигает дорожку: клип под точкой разрезается, всё правее отъезжает на `duration`.
    pub(super) fn open_space(
        &mut self,
        track: TrackId,
        at: Time,
        duration: Time,
        links: LinkPolicy,
    ) -> Result<(), ClipOpError> {
        self.cut_track_at(track, at, links)?;
        let clips = self.track(track).ok_or(ClipOpError::TrackNotFound)?.clips();
        let moving: Vec<ClipId> = clips
            .iter()
            .filter(|clip| clip.start() >= at)
            .map(Clip::id)
            .collect();
        let shifts: HashMap<ClipId, i64> = self
            .with_partners(&moving, links)
            .into_iter()
            .map(|clip| (clip, duration.ticks()))
            .collect();
        self.shift_clips(&shifts)
    }

    /// Убирает с дорожки всё, что попадает в промежуток; остальное стоит на месте.
    fn clear_range(
        &mut self,
        track: TrackId,
        range: TimeRange,
        links: LinkPolicy,
        knowledge: &Knowledge,
    ) -> Result<(), ClipOpError> {
        self.cut_track_at(track, range.start(), links)?;
        self.cut_track_at(track, range.end(), links)?;
        let clips = self.track(track).ok_or(ClipOpError::TrackNotFound)?.clips();
        let covered: Vec<ClipId> = clips
            .iter()
            .filter(|clip| range.contains(clip.start()))
            .map(Clip::id)
            .collect();
        self.delete_clips(&covered, GapPolicy::Keep, links, knowledge)?;
        Ok(())
    }

    fn cut_track_at(
        &mut self,
        track: TrackId,
        at: Time,
        links: LinkPolicy,
    ) -> Result<(), ClipOpError> {
        let track = self.track(track).ok_or(ClipOpError::TrackNotFound)?;
        if track.locked() {
            return Err(ClipOpError::TrackLocked);
        }
        let crossing: Vec<ClipId> = track
            .clips()
            .iter()
            .filter(|clip| clip.start() < at && at < clip.end())
            .map(Clip::id)
            .collect();
        if !crossing.is_empty() {
            self.split_anywhere(&crossing, at, links)?;
        }
        Ok(())
    }
}

impl Track {
    pub(super) fn is_free_at(&self, range: TimeRange) -> bool {
        self.clips()
            .iter()
            .all(|clip| clip.end() <= range.start() || range.end() <= clip.start())
    }
}

#[cfg(test)]
#[path = "source_edits_tests.rs"]
mod tests;
