use super::*;
use crate::model::{
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    motion::{Edge, MovePreset, Subject},
    physics::LinkKind,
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

    fn receivers(&self, selected: &[ClipId], target: EffectTarget) -> Receivers {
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
    assert_eq!(receivers.skipped, [SkipReason::NoPicture]);
    assert!(receivers.is_several());
}

#[test]
fn locked_tracks_and_lost_files_are_skipped_with_their_reasons() {
    let mut scene = Scene::new();
    let [a, b] = scene.pictures;
    scene.lock_track_of(a);
    let receivers = scene.receivers(&[a, b], EffectTarget::Picture);
    assert_eq!(receivers.clips, [b]);
    assert_eq!(receivers.skipped, [SkipReason::LockedTrack]);
    let lost = [scene.media[1]];
    let receivers = scene
        .project
        .effect_receivers(&[a, b], EffectTarget::Picture, &lost);
    assert!(receivers.clips.is_empty());
    let reasons = [SkipReason::LockedTrack, SkipReason::MissingFile];
    assert_eq!(receivers.skipped, reasons);
}

#[test]
fn pasted_attributes_count_a_pair_once_and_name_what_is_left_out() {
    let mut scene = Scene::new();
    let ([a, b], [sound_a, _]) = (scene.pictures, scene.sounds);
    let fragment = scene.project.copy_clip_fragment(&[a, sound_a]).unwrap();
    let picture_only = scene.project.copy_clip_fragment(&[a]).unwrap();
    let lone = [b, scene.music];
    let receivers = scene
        .project
        .pasted_attribute_receivers(&picture_only, &lone, &[]);
    assert_eq!((receivers.clips.clone(), receivers.got), (vec![b], 1));
    assert_eq!(receivers.skipped, [SkipReason::NotAlike]);

    // Заперта одна половина пары: вторая получает, а человеку всё равно есть о чём сказать.
    scene.lock_track_of(sound_a);
    let pair = [a, sound_a];
    let receivers = scene
        .project
        .pasted_attribute_receivers(&fragment, &pair, &[]);
    assert_eq!((receivers.clips.clone(), receivers.got), (vec![a], 1));
    assert_eq!(receivers.skipped, [SkipReason::LockedTrack]);
    assert!(receivers.is_several());
}

#[test]
fn physics_and_movement_pass_over_what_cannot_take_them() {
    let scene = Scene::new();
    let ([a, b], [sound_a, _]) = (scene.pictures, scene.sounds);
    let rope = PhysicsRole::Link(LinkKind::Rope);
    let receivers = scene.project.body_receivers(&[a, sound_a, b], rope, &[]);
    assert!(receivers.clips.is_empty());
    assert_eq!(receivers.skipped, [SkipReason::Unfit, SkipReason::Unfit]);

    let fade = MotionKind::Move {
        edge: Edge::In,
        movement: MovePreset::Fade.movement(Subject::Picture),
    };
    let wanted = [(a, fade.clone()), (b, fade)];
    let chosen = [a, sound_a, b, scene.music];
    let receivers = scene.project.motion_receivers(&chosen, &wanted, &[]);
    assert_eq!((receivers.clips.clone(), receivers.got), (vec![a, b], 2));
    assert_eq!(receivers.skipped, [SkipReason::NoPicture]);
}
