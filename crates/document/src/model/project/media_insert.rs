//! Вставка материала в монтаж вместе с его звуком.
//!
//! Видео со звуком встаёт связанной парой клипов, видео без звука — одним клипом картинки,
//! звуковой файл — одним клипом звука. Пустых звуковых клипов не бывает.
use super::{ClipContent, ClipOpError, ClipSpec, Project, TrackKind};
use crate::model::{
    ids::{ClipId, TrackId},
    media::MediaKind,
    time::TimeRange,
};

/// Куда встаёт основной клип материала.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaPlace {
    Track(TrackId),
    NewTrack(NewTrackPlace),
}

/// Место новой дорожки в списке: он идёт сверху вниз, верхняя картинка закрывает нижнюю.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewTrackPlace {
    Above(TrackId),
    Bottom,
}

impl Project {
    /// Номер строки, на которую встанет новая дорожка.
    pub(super) fn new_track_index(&self, place: NewTrackPlace) -> Result<usize, ClipOpError> {
        match place {
            NewTrackPlace::Above(neighbour) => self
                .tracks()
                .iter()
                .position(|track| track.id() == neighbour)
                .ok_or(ClipOpError::TrackNotFound),
            NewTrackPlace::Bottom => Ok(self.tracks().len()),
        }
    }
}

/// Клип и дорожка, на которую он встал.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsertedClip {
    pub clip: ClipId,
    pub track: TrackId,
    pub track_is_new: bool,
}

/// Что появилось в документе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsertedMedia {
    pub main: InsertedClip,
    /// Звук видеофайла; связан с основным клипом.
    pub sound: Option<InsertedClip>,
}

impl Project {
    /// Документ меняется только при полном успехе: звук ищет себе место сам,
    /// поэтому после вставки основного клипа отказать уже нечему.
    pub(crate) fn insert_media(
        &mut self,
        spec: ClipSpec,
        place: MediaPlace,
    ) -> Result<InsertedMedia, ClipOpError> {
        let sound = self.sound_of(&spec);
        let main = match place {
            MediaPlace::Track(track) => InsertedClip {
                clip: self.insert_clip_checked(track, spec)?,
                track,
                track_is_new: false,
            },
            MediaPlace::NewTrack(place) => {
                let (track, clip) = self.insert_clip_on_new_track(spec, place)?;
                InsertedClip {
                    clip,
                    track,
                    track_is_new: true,
                }
            }
        };
        let sound = sound
            .map(|spec| self.insert_sound(spec, main.clip))
            .transpose()?;
        Ok(InsertedMedia { main, sound })
    }

    /// Описание звукового клипа, если у материала с картинкой есть звук.
    fn sound_of(&self, spec: &ClipSpec) -> Option<ClipSpec> {
        let streams = match &spec.content {
            ClipContent::Media(media) => self.media_source(*media)?.streams(),
            ClipContent::Compound(compound) => self.compound(*compound)?.streams(),
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Instrument(_)
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Force => {
                return None;
            }
        };
        (streams.has(MediaKind::Audio) && spec.stream() == MediaKind::Video).then(|| {
            let mut sound = spec.clone().with_stream(MediaKind::Audio);
            // Картинки у звука нет: двигать нечего, и файл таких движений не вернул бы.
            sound.motions.clear();
            sound
        })
    }

    fn insert_sound(
        &mut self,
        spec: ClipSpec,
        picture: ClipId,
    ) -> Result<InsertedClip, ClipOpError> {
        let placed = match self.free_audio_track(spec.timeline) {
            Some(track) => InsertedClip {
                clip: self.add_clip(track, spec)?,
                track,
                track_is_new: false,
            },
            None => {
                let (track, clip) = self.insert_clip_on_new_track(spec, NewTrackPlace::Bottom)?;
                InsertedClip {
                    clip,
                    track,
                    track_is_new: true,
                }
            }
        };
        self.link_clips(&[picture, placed.clip])?;
        Ok(placed)
    }

    /// Первая звуковая дорожка, где на это время ничего не лежит.
    pub(super) fn free_audio_track(&self, range: TimeRange) -> Option<TrackId> {
        self.tracks()
            .iter()
            .filter(|track| track.kind() == TrackKind::Audio && !track.locked())
            .filter(|track| !track.holds_only_layers())
            .find(|track| track.is_free_at(range))
            .map(|track| track.id())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        media::{MediaSourceSpec, MediaStreams},
        project::Speed,
        settings::ProjectSettings,
        time::Time,
    };

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    fn insert(project: &mut Project, streams: MediaStreams, start: f64) -> InsertedMedia {
        let source = project
            .add_source(MediaSourceSpec::new("clip", streams, seconds(4.0)))
            .unwrap();
        let spec = ClipSpec::media_stream(
            "clip",
            source,
            streams.primary(),
            TimeRange::new(seconds(start), seconds(start + 4.0)).unwrap(),
            Time::ZERO,
            Speed::NORMAL,
        );
        project
            .insert_media(spec, MediaPlace::NewTrack(NewTrackPlace::Bottom))
            .unwrap()
    }

    const VIDEO_WITH_SOUND: MediaStreams = MediaStreams {
        video: true,
        audio: true,
    };

    #[test]
    fn video_with_sound_becomes_a_linked_pair() {
        let mut project = Project::new(ProjectSettings::default());
        let inserted = insert(&mut project, VIDEO_WITH_SOUND, 0.0);
        let sound = inserted.sound.expect("звук встал рядом с картинкой");
        assert_eq!(project.linked_partners(inserted.main.clip), [sound.clip]);
        let picture = project.clip(inserted.main.clip).unwrap();
        let voice = project.clip(sound.clip).unwrap();
        assert_eq!(picture.timeline(), voice.timeline());
        assert_eq!(voice.stream(), MediaKind::Audio);
    }

    #[test]
    fn silent_video_and_audio_files_stay_single_clips() {
        for kind in [MediaKind::Video, MediaKind::Audio] {
            let mut project = Project::new(ProjectSettings::default());
            let inserted = insert(&mut project, MediaStreams::only(kind), 0.0);
            assert_eq!(inserted.sound, None);
            assert_eq!(project.clip_count(), 1);
            assert_eq!(project.tracks().len(), 1);
        }
    }

    #[test]
    fn sound_reuses_a_free_track_and_never_covers_another_clip() {
        let mut project = Project::new(ProjectSettings::default());
        let first = insert(&mut project, VIDEO_WITH_SOUND, 0.0).sound.unwrap();
        let next = insert(&mut project, VIDEO_WITH_SOUND, 4.0).sound.unwrap();
        assert_eq!(next.track, first.track);
        let over = insert(&mut project, VIDEO_WITH_SOUND, 2.0).sound.unwrap();
        assert!(over.track_is_new);
        // Заблокированную дорожку звук тоже обходит.
        for track in [first.track, over.track] {
            project
                .set_track_state(track, crate::model::project::TrackState::Lock(true))
                .unwrap();
        }
        let last = insert(&mut project, VIDEO_WITH_SOUND, 20.0).sound.unwrap();
        assert!(last.track_is_new);
    }

    #[test]
    fn refused_picture_leaves_no_sound_behind() {
        let mut project = Project::new(ProjectSettings::default());
        let audio_track = project.add_track(TrackKind::Audio, "A1");
        let source = project
            .add_source(MediaSourceSpec::new("clip", VIDEO_WITH_SOUND, seconds(4.0)))
            .unwrap();
        let before = project.clone();
        let spec = ClipSpec::media(
            "clip",
            source,
            TimeRange::new(Time::ZERO, seconds(4.0)).unwrap(),
            Time::ZERO,
            Speed::NORMAL,
        );
        assert!(
            project
                .insert_media(spec, MediaPlace::Track(audio_track))
                .is_err()
        );
        assert_eq!(project, before);
    }
}
