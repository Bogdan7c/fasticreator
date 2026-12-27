//! Слои эффектов: где встают, куда не пускаются и как уживаются с обычными клипами.

use super::*;
use crate::model::creative::{EffectKind, Joint};
use crate::model::effects::BuiltInEffect;
use crate::model::knowledge::Knowledge;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::motion::{Edge, MotionKind};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

fn effect(effect: BuiltInEffect) -> EffectKind {
    EffectKind::from(effect)
}

struct Film {
    project: Project,
    media: MediaId,
}

/// Фильм со звуком на [0, 10): главная видеодорожка и звук под ней.
fn film() -> Film {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let source = MediaSourceSpec::new("film", streams, seconds(60.0));
    let media = project.add_source(source).unwrap();
    let mut film = Film { project, media };
    film.put(
        range(0.0, 10.0),
        MediaPlace::NewTrack(NewTrackPlace::Bottom),
    );
    film
}

impl Film {
    fn spec(&self, at: TimeRange) -> ClipSpec {
        ClipSpec::media("film", self.media, at, Time::ZERO, Speed::NORMAL)
    }

    fn put(&mut self, at: TimeRange, place: MediaPlace) -> InsertedMedia {
        let spec = self.spec(at);
        self.project.insert_media(spec, place).unwrap()
    }

    /// Кладёт слой туда, куда его положил бы бросок мимо дорожек.
    fn layer(&mut self, kind: BuiltInEffect, at: TimeRange) -> ClipId {
        let stream = stream_of(kind.description().target());
        let place = self.project.layer_place(stream, at, None).unwrap();
        let layer = self.project.insert_effect_layer(effect(kind), at, place);
        layer.unwrap().main.clip
    }

    fn row_of(&self, clip: ClipId) -> usize {
        let mut tracks = self.project.tracks().iter();
        tracks.position(|track| track.clip(clip).is_some()).unwrap()
    }
}

#[test]
fn layer_stands_right_above_the_material_of_its_time() {
    let mut film = film();
    let first = film.layer(BuiltInEffect::Vignette, range(1.0, 3.0));
    assert_eq!(film.row_of(first), 0, "новая дорожка над главной");
    let clip = film.project.clip(first).unwrap();
    assert_eq!(clip.title(), "Vignette");
    assert_eq!(clip.effects().instances().len(), 1);

    // Рядом по времени — та же дорожка, внахлёст — ещё одна сверху.
    let tracks = film.project.tracks().len();
    let next = film.layer(BuiltInEffect::Tint, range(3.0, 5.0));
    assert_eq!(film.row_of(next), 0);
    assert_eq!(film.project.tracks().len(), tracks);
    let over = film.layer(BuiltInEffect::Tint, range(2.0, 4.0));
    assert_eq!((film.row_of(over), film.row_of(first)), (0, 1));

    // Звуковой эффект встаёт над звуком, а не над картинкой.
    let sound = film.layer(BuiltInEffect::LowPass, range(1.0, 3.0));
    let track = &film.project.tracks()[film.row_of(sound)];
    assert_eq!(track.kind(), TrackKind::Audio);
    assert!(track.holds_only_layers());
}

#[test]
fn layer_goes_to_the_pointed_track_only_if_it_is_free_and_not_the_main_one() {
    let mut film = film();
    let layer = film.layer(BuiltInEffect::Tint, range(0.0, 2.0));
    let own = film.project.tracks()[film.row_of(layer)].id();
    let main = film.project.main_track().unwrap();
    let place = |project: &Project, at, pointed| {
        project
            .layer_place(MediaKind::Video, at, Some(pointed))
            .unwrap()
    };
    assert_eq!(
        place(&film.project, range(4.0, 6.0), own),
        MediaPlace::Track(own)
    );
    // Главная дорожка свободна после фильма, но слою под ней менять нечего.
    assert_eq!(
        place(&film.project, range(12.0, 14.0), main),
        MediaPlace::Track(own)
    );
    // Занятое место: слой не вытесняет соседа, а встаёт выше.
    assert_eq!(
        place(&film.project, range(1.0, 3.0), own),
        MediaPlace::NewTrack(NewTrackPlace::Above(own))
    );
    film.project
        .set_track_state(own, TrackState::Lock(true))
        .unwrap();
    assert_ne!(
        place(&film.project, range(4.0, 6.0), own),
        MediaPlace::Track(own)
    );
}

#[test]
fn empty_montage_refuses_a_layer_by_name() {
    let mut project = Project::new(Default::default());
    let refusal = Err(ClipOpError::NothingBeneathLayer);
    assert_eq!(
        project.layer_place(MediaKind::Video, range(0.0, 1.0), None),
        refusal
    );
    project.add_track(TrackKind::Audio, "A1");
    assert_eq!(
        project.layer_place(MediaKind::Audio, range(0.0, 1.0), None),
        refusal
    );
}

#[test]
fn layer_never_gets_onto_the_main_track() {
    let mut film = film();
    let layer = film.layer(BuiltInEffect::Tint, range(0.0, 2.0));
    let main = film.project.main_track().unwrap();
    let before = film.project.clone();
    let refusal = Placement::Refused(ClipOpError::LayerOnMainTrack);
    let onto_main = film.project.plan_move(layer, main, seconds(12.0), &[]);
    assert_eq!(onto_main, refusal);
    let direct = film.project.insert_effect_layer(
        effect(BuiltInEffect::Tint),
        range(12.0, 14.0),
        MediaPlace::Track(main),
    );
    assert_eq!(direct.map(|_| ()), Err(ClipOpError::LayerOnMainTrack));
    assert_eq!(film.project, before);
}

#[test]
fn new_material_does_not_hide_on_a_track_of_layers() {
    let mut film = film();
    let layer = film.layer(BuiltInEffect::Tint, range(0.0, 2.0));
    let sound = film.layer(BuiltInEffect::LowPass, range(0.0, 2.0));
    let layers = [layer, sound].map(|clip| film.project.tracks()[film.row_of(clip)].id());
    // Вставка поверх фильма: дорожка слоёв в это время свободна, но клип на ней
    // оказался бы над слоем.
    let spec = film.spec(range(5.0, 7.0));
    let inserted = film.project.connect_clip(spec).unwrap();
    for clip in inserted.sound.into_iter().chain([inserted.main]) {
        assert!(!layers.contains(&film.project.tracks()[film.row_of(clip.clip)].id()));
    }
}

#[test]
fn layer_can_be_copied_split_and_trimmed_like_any_clip() {
    let mut film = film();
    let layer = film.layer(BuiltInEffect::Tint, range(1.0, 5.0));
    film.project
        .split_clips(&[layer], seconds(3.0), LinkPolicy::PreserveLinks)
        .unwrap();
    let track = &film.project.tracks()[film.row_of(layer)];
    let parts: Vec<_> = track
        .clips()
        .iter()
        .map(|clip| (clip.start(), clip.effects().instances().len()))
        .collect();
    assert_eq!(parts, [(seconds(1.0), 1), (seconds(3.0), 1)]);
}

#[test]
fn layers_are_not_joined_by_transitions() {
    let mut film = film();
    let left = film.layer(BuiltInEffect::Tint, range(1.0, 3.0));
    let right = film.layer(BuiltInEffect::Vignette, range(3.0, 5.0));
    let dissolve = crate::test_support::transition("cross_dissolve");
    let refused = film.project.add_transition(
        crate::test_support::cut(left, right),
        seconds(1.0),
        dissolve,
    );
    assert_eq!(
        refused.map(|_| ()),
        Err(ClipOpError::EffectUnsupportedForClip)
    );

    // Своей картинки, которую привёл бы переход, нет ни у слоя, ни у звука.
    let film = &mut film.project;
    let mut clips = film.tracks().iter().flat_map(|track| track.clips());
    let sound = clips.find(|clip| clip.stream() == MediaKind::Audio);
    let sound = sound.unwrap().id();
    let fade = crate::test_support::transition("cross_dissolve");
    for clip in [left, sound] {
        let entrance = MotionEdit::Add(MotionKind::Join {
            edge: Edge::In,
            duration: seconds(1.0),
            effect: fade.clone(),
        });
        let refused = film.edit_clip_motion(clip, entrance, &Knowledge::default());
        assert_eq!(refused, Err(ClipOpError::MotionRejected));
        let nowhere = film.joint_at(clip, seconds(0.0));
        assert!(!matches!(nowhere, Ok(Joint::Entrance(_))), "{nowhere:?}");
    }
    // А плавно набрать силу слой может.
    let edge = Edge::In;
    let length = seconds(0.5);
    let edit = MotionEdit::Stretch { edge, length };
    film.edit_clip_motion(left, edit, &Knowledge::default())
        .unwrap();
    assert_eq!(film.clip(left).unwrap().edge_motion(edge), length);
}
