//! Дубли голоса: новый ложится поверх прежних, но ни один не пропадает.
use super::{
    Clip, ClipOpError, ClipSpec, CompoundId, InsertedMedia, LinkPolicy, MediaPlace, NewTrackPlace,
    Project, SequenceId, Speed, Track, TrackKind, TrackState,
};
use crate::model::ids::{ClipId, MediaId, TrackId};
use crate::model::media::MediaKind;
use crate::model::sound_care::{RoleChoice, SoundRole};
use crate::model::time::{Time, TimeRange};

/// Остальные дубли этого монтажа. Который из двух новее, решает время, когда их сказали: на монтаж они встают и не по порядку, если диск держал файл.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OtherTakes {
    /// Сказанные раньше: под новым дублем они молчат.
    pub older: Vec<ClipId>,
    /// Сказанные позже: под ними молчит он сам.
    pub newer: Vec<ClipId>,
}

impl OtherTakes {
    fn have(&self, clip: ClipId) -> bool {
        self.older.contains(&clip) || self.newer.contains(&clip)
    }
}

/// Где на монтаже звучит дубль.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TakePlace {
    pub timeline: TimeRange,
    /// С какого места файла: перед началом в нём лежит звук, записанный во время отсчёта.
    pub source_start: Time,
}

impl Project {
    /// Дорожка для дубля: та, где лежат только другие дубли `takes`, пустая, а иначе новая. На дорожку
    /// с музыкой голос не встаёт: у них разная громкость и разное занятие. На выключенную тоже:
    /// человек не услышал бы того, что только что сказал.
    pub fn place_for_voice(&self, range: TimeRange, takes: &OtherTakes) -> MediaPlace {
        let holds_takes = |track: &&Track| {
            let mut clips = track.clips().iter();
            !track.clips().is_empty() && clips.all(|clip| takes.have(clip.id))
        };
        let free = || {
            self.tracks().iter().filter(|track| {
                let is_usable = !track.locked() && !track.muted();
                track.kind() == TrackKind::Audio && is_usable && track.is_free_at(range)
            })
        };
        let found = free()
            .find(holds_takes)
            .or_else(|| free().find(|track| track.clips().is_empty()));
        found.map_or(MediaPlace::NewTrack(NewTrackPlace::Bottom), |track| {
            MediaPlace::Track(track.id())
        })
    }

    /// Ставит дубль из файла `media`. Прежние дубли в это же время выключаются ровно на его
    /// длину: остаются на своих местах, и любой можно включить обратно. А под теми, что сказаны
    /// позже, выключается он сам.
    pub(crate) fn insert_voice_take(
        &mut self,
        media: MediaId,
        place: TakePlace,
        takes: &OtherTakes,
    ) -> Result<InsertedMedia, ClipOpError> {
        let name = self
            .media_source(media)
            .ok_or(ClipOpError::MediaSourceNotFound)?
            .name()
            .to_owned();
        let range = place.timeline;
        let track = self.place_for_voice(range, takes);
        for clip in &takes.older {
            self.silence_take(*clip, range)?;
        }
        let (stream, speed) = (MediaKind::Audio, Speed::NORMAL);
        let spec = ClipSpec::media_stream(&name, media, stream, range, place.source_start, speed);
        let inserted = self.insert_media(spec, track)?;
        self.mark_as_voice(inserted.main.track)?;
        self.join_solo(inserted.main.track)?;
        for over in self.heard_ranges(&takes.newer) {
            // Прошлый такой отрезок мог уже разрезать дубль.
            let track = self.track(inserted.main.track);
            let pieces = track.into_iter().flat_map(Track::clips);
            let pieces = pieces.filter(|clip| clip.media_source() == Some(media));
            let pieces: Vec<ClipId> = pieces.map(Clip::id).collect();
            for piece in pieces {
                self.silence_take(piece, over)?;
            }
        }
        Ok(inserted)
    }

    /// Звучит ли в `range` хоть один из этих дублей.
    pub fn sounds_over(&self, range: TimeRange, takes: &[ClipId]) -> bool {
        let heard = self.heard_ranges(takes);
        heard.iter().any(|own| own.intersects(range))
    }

    /// Где звучат эти дубли. Выключенный человеком не звучит, и заслонять ему нечего.
    fn heard_ranges(&self, takes: &[ClipId]) -> Vec<TimeRange> {
        let clips = self.tracks().iter().flat_map(Track::clips);
        let heard = clips.filter(|clip| clip.enabled() && takes.contains(&clip.id));
        heard.map(Clip::timeline).collect()
    }

    /// Выключает часть дубля внутри `range`. На запертой дорожке всё остаётся как есть.
    fn silence_take(&mut self, clip: ClipId, range: TimeRange) -> Result<(), ClipOpError> {
        let track = self
            .tracks()
            .iter()
            .find(|track| track.clip(clip).is_some());
        let Some(known) = track
            .filter(|track| !track.locked())
            .and_then(|t| t.clip(clip))
        else {
            return Ok(());
        };
        if !known.enabled() || !known.timeline().intersects(range) {
            return Ok(());
        }
        let covered = known.timeline();
        let mut inside = clip;
        if covered.start() < range.start() {
            inside = self.split_clip(clip, range.start())?;
        }
        if range.end() < covered.end() {
            self.split_clip(inside, range.end())?;
        }
        self.set_clips_enabled(&[inside], false, LinkPolicy::IgnoreLinks)?;
        Ok(())
    }

    /// Короткую реплику программа приняла бы за звуковой эффект. Выбор человека не меняется.
    fn mark_as_voice(&mut self, track: TrackId) -> Result<(), ClipOpError> {
        let known = self.track(track).ok_or(ClipOpError::TrackNotFound)?;
        if known.mix().role == RoleChoice::Guessed {
            let voice = TrackState::Role(RoleChoice::Chosen(SoundRole::Voice));
            self.set_track_state(track, voice)?;
        }
        Ok(())
    }

    /// Слушают только соло: дубль присоединяется к ним, иначе его не было бы слышно.
    fn join_solo(&mut self, track: TrackId) -> Result<(), ClipOpError> {
        let known = self.track(track).ok_or(ClipOpError::TrackNotFound)?;
        if self.is_silenced(known, self.tracks()) {
            self.set_track_state(track, TrackState::Solo(true))?;
        }
        Ok(())
    }

    /// Останутся ли в `range` звучать прежние дубли, которых новый не выключит: на запертой
    /// дорожке и внутри составных клипов.
    pub fn keeps_voice_takes_sounding(
        &self,
        range: TimeRange,
        is_take: impl Fn(&str) -> bool,
    ) -> bool {
        let tracks = self.tracks().iter();
        let heard = tracks.filter(|track| !self.is_silenced(track, self.tracks()));
        heard.into_iter().any(|track| {
            let clips = track.clips().iter();
            clips
                .filter(|clip| clip.enabled() && clip.timeline().intersects(range))
                .any(|clip| match clip.compound() {
                    Some(compound) => self.compound_holds_take(compound, &is_take),
                    None => track.locked() && self.is_voice_take(clip, &is_take),
                })
        })
    }

    fn compound_holds_take(&self, outer: CompoundId, is_take: &impl Fn(&str) -> bool) -> bool {
        self.compounds()
            .iter()
            .filter(|inner| self.compound_contains(outer, inner.id()))
            .filter_map(|inner| self.montage(SequenceId::Compound(inner.id())))
            .flat_map(|montage| montage.clips())
            .any(|clip| clip.enabled() && self.is_voice_take(clip, is_take))
    }

    fn is_voice_take(&self, clip: &Clip, is_take: &impl Fn(&str) -> bool) -> bool {
        let source = clip
            .media_source()
            .and_then(|media| self.media_source(media));
        source
            .and_then(|source| source.asset_path())
            .is_some_and(is_take)
    }

    /// Клипы открытого монтажа, чьи файлы подходят под `is_take`.
    pub fn voice_takes(&self, is_take: impl Fn(&str) -> bool) -> Vec<ClipId> {
        let clips = self.tracks().iter().flat_map(Track::clips);
        let recorded = clips.filter(|clip| self.is_voice_take(clip, &is_take));
        recorded.map(Clip::id).collect()
    }
}

#[cfg(test)]
#[path = "voice_takes_tests.rs"]
mod tests;
