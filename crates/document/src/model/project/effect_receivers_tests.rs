use super::*;
use crate::model::{
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    project::{ClipSpec, Speed, TrackKind, TrackState},
    settings::ProjectSettings,
    time::{Time, TimeRange},
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Два клипа с картинкой и звуком на своих дорожках, связанные попарно, и отдельная музыка.
struct Scene {
    project: Project,
    media: [MediaId; 2],
    pictures: [ClipId; 2],
    sounds: [ClipId; 2],
    music: ClipId,
}

impl Scene {
    fn new() -> Self {
        let mut project = Project::new(ProjectSettings::default());
        let media = ["a.mp4", "b.mp4"].map(|name| {
            let streams = MediaStreams {
                video: true,
                audio: true,
            };
            let spec = MediaSourceSpec::new(name, streams, seconds(10.0));
            project.add_source(spec).unwrap()
        });
        let mut place = |kind, stream, media: MediaId| {
            let track = project.add_track(kind, "T");
            let range = TimeRange::new(Time::ZERO, seconds(2.0)).unwrap();
            let spec =
                ClipSpec::media_stream("clip", media, stream, range, Time::ZERO, Speed::NORMAL);
            project.add_clip(track, spec).unwrap()
        };
        let pictures = media.map(|media| place(TrackKind::Video, MediaKind::Video, media));
        let sounds = media.map(|media| place(TrackKind::Audio, MediaKind::Audio, media));
        let music = place(TrackKind::Audio, MediaKind::Audio, media[0]);
        for (picture, sound) in pictures.into_iter().zip(sounds) {
            project.link_clips(&[picture, sound]).unwrap();
        }
        Self {
            project,
            media,
            pictures,
            sounds,
            music,
        }
    }

    fn lock_track_of(&mut self, clip: ClipId) {
        let mut tracks = self.project.tracks().iter();
        let track = tracks.find(|track| track.clips().iter().any(|held| held.id() == clip));
        let track = track.unwrap().id();
        self.project
            .set_track_state(track, TrackState::Lock(true))
            .unwrap();
    }

    fn receivers(&self, selected: &[ClipId], target: EffectTarget) -> EffectReceivers {
        self.project.effect_receivers(selected, target, &[])
    }
}

#[test]
fn a_picture_with_its_sound_is_one_clip_and_each_effect_finds_its_half() {
    let scene = Scene::new();
    let ([a, b], [sound_a, sound_b]) = (scene.pictures, scene.sounds);
    let all = [sound_a, a, b, sound_b];
    let pictures = scene.receivers(&all, EffectTarget::Picture);
    assert_eq!(pictures.clips, [a, b]);
    assert!(pictures.skipped.is_empty());
    let sounds = scene.receivers(&all, EffectTarget::Sound);
    assert_eq!(sounds.clips, [sound_a, sound_b]);
    assert!(sounds.skipped.is_empty());
    assert!(
        !scene
            .receivers(&[a, sound_a], EffectTarget::Picture)
            .is_several()
    );
    // Выделена одна половина пары: эффект другой половины всё равно её.
    let partner = scene.receivers(&[a, b], EffectTarget::Sound);
    assert_eq!(partner.clips, [sound_a, sound_b]);
}

#[test]
fn a_clip_without_what_the_effect_changes_is_named_as_skipped() {
    let scene = Scene::new();
    let [a, _] = scene.pictures;
    let receivers = scene.receivers(&[a, scene.music], EffectTarget::Picture);
    assert_eq!(receivers.clips, [a]);
    assert_eq!(receivers.skipped, [EffectSkip::NoTarget]);
    assert!(receivers.is_several());
}

#[test]
fn locked_tracks_and_lost_files_are_skipped_with_their_reasons() {
    let mut scene = Scene::new();
    let [a, b] = scene.pictures;
    scene.lock_track_of(a);
    let receivers = scene.receivers(&[a, b], EffectTarget::Picture);
    assert_eq!(receivers.clips, [b]);
    assert_eq!(receivers.skipped, [EffectSkip::LockedTrack]);
    let lost = [scene.media[1]];
    let receivers = scene
        .project
        .effect_receivers(&[a, b], EffectTarget::Picture, &lost);
    assert!(receivers.clips.is_empty());
    let reasons = [EffectSkip::LockedTrack, EffectSkip::MissingFile];
    assert_eq!(receivers.skipped, reasons);
}
