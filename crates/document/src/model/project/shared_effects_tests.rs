use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    clip_style::ClipStyle,
    creative::EffectPlacement,
    effect_name::EffectName,
    effects::BuiltInEffect,
    ids::TrackId,
    keyframe::KeyframeParameter,
    mask::{MaskOwner, MaskShape, MaskTemplate},
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    project::{ClipSpec, MaskEdit, Speed, TrackKind, TrackState},
    settings::ProjectSettings,
    time::TimeRange,
};
use crate::test_support::knob;

/// Ни одной правки.
const NOTHING: [f32; 0] = [];

struct Scene {
    project: Project,
    media: MediaId,
    track: TrackId,
}

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

impl Scene {
    fn new() -> Self {
        let mut project = Project::new(ProjectSettings::default());
        let media = film(&mut project, "film.mp4");
        let track = project.add_track(TrackKind::Video, "V1");
        Self {
            project,
            media,
            track,
        }
    }

    /// Клип файла `media` длиной две секунды.
    fn clip_of(&mut self, media: MediaId, start: f64) -> ClipId {
        let range = TimeRange::new(seconds(start), seconds(start + 2.0)).unwrap();
        let video = MediaKind::Video;
        let speed = Speed::NORMAL;
        let spec = ClipSpec::media_stream("clip", media, video, range, Time::ZERO, speed);
        self.project.add_clip(self.track, spec).unwrap()
    }

    fn clip(&mut self, start: f64) -> ClipId {
        self.clip_of(self.media, start)
    }

    fn correct(&mut self, clip: ClipId) -> EffectId {
        let kind = EffectKind::from(BuiltInEffect::Correction);
        self.project.add_clip_effect(clip, kind).unwrap()
    }

    fn share(&mut self, clip: ClipId, effect: EffectId, target: ShareTarget) {
        let shared = self.project.share_clip_effect(clip, effect, target);
        assert_eq!(shared, Ok(EditOutcome::Changed));
    }

    fn expose(&mut self, clip: ClipId, effect: EffectId, stops: f32) {
        let kind = self.effects(clip);
        let kind = kind.iter().find(|it| it.id() == effect).unwrap().kind();
        let kind = kind.with_value(knob("exposure"), &stops.into()).unwrap();
        self.project
            .set_clip_effect_kind(clip, effect, kind)
            .unwrap();
    }

    fn effects(&self, clip: ClipId) -> Vec<EffectInstance> {
        let clip = self.project.clip(clip).unwrap();
        clip.effects().instances().to_vec()
    }

    /// Экспозиция каждой правки клипа.
    fn exposures(&self, clip: ClipId) -> Vec<f32> {
        let effects = self.effects(clip).into_iter();
        let value = |effect: EffectInstance| effect.value_at(knob("exposure"), Time::ZERO);
        effects
            .filter_map(|effect| value(effect)?.number())
            .collect()
    }

    fn lock(&mut self, locked: bool) {
        let state = TrackState::Lock(locked);
        self.project.set_track_state(self.track, state).unwrap();
    }
}

fn film(project: &mut Project, name: &str) -> MediaId {
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let spec = MediaSourceSpec::new(name, streams, seconds(60.0));
    project.add_source(spec).unwrap()
}

#[test]
fn a_change_reaches_every_clip_of_the_group_and_no_other() {
    let mut scene = Scene::new();
    let [a, b, c] = [0.0, 2.0, 4.0].map(|start| scene.clip(start));
    let effect = scene.correct(a);
    scene.share(a, effect, ShareTarget::Clips(vec![a, b]));
    scene.expose(a, effect, 1.5);
    assert_eq!(scene.exposures(b), [1.5]);
    assert_eq!(scene.exposures(c), NOTHING);

    // С любого клипа группы: главного среди них нет.
    let own = scene.effects(b)[0].id();
    assert_ne!(own, effect);
    scene.expose(b, own, -1.0);
    assert_eq!(scene.exposures(a), [-1.0]);
    let project = &mut scene.project;
    project.set_clip_effect_enabled(b, own, false).unwrap();
    project
        .rename_clip_effect(b, own, EffectName::new("Skin"))
        .unwrap();
    let there = &scene.effects(a)[0];
    assert!(!there.enabled() && there.title() == "Skin");

    // Группу расширяют, а не заводят новую; повтор ничего не удваивает.
    scene.share(a, effect, ShareTarget::Clips(vec![b, c]));
    scene.expose(c, scene.effects(c)[0].id(), 0.5);
    for clip in [a, b, c] {
        assert_eq!(scene.exposures(clip), [0.5]);
    }
    let shared = scene.effects(a)[0].shared().unwrap();
    assert_eq!(scene.project.clips_sharing(shared.id), 3);
}

#[test]
fn a_detached_correction_lives_on_its_own() {
    let mut scene = Scene::new();
    let [a, b, c] = [0.0, 2.0, 4.0].map(|start| scene.clip(start));
    let effect = scene.correct(a);
    scene.share(a, effect, ShareTarget::Clips(vec![b, c]));
    let own = scene.effects(b)[0].id();
    let detached = scene.project.detach_clip_effect(b, own);
    assert_eq!(detached, Ok(EditOutcome::Changed));
    scene.expose(a, effect, 2.0);
    assert_eq!(scene.exposures(b), [0.0]);
    assert_eq!(scene.exposures(c), [2.0]);

    // Убрать можно с одного клипа или отовсюду.
    scene
        .project
        .remove_clip_effect(c, scene.effects(c)[0].id())
        .unwrap();
    assert_eq!(scene.exposures(a), [2.0]);
    scene.share(a, effect, ShareTarget::Clips(vec![c]));
    scene
        .project
        .remove_shared_effect(c, scene.effects(c)[0].id())
        .unwrap();
    assert_eq!(scene.exposures(a), NOTHING);
    assert_eq!(scene.exposures(b), [0.0], "отвязанная осталась");
}

#[test]
fn a_correction_of_a_file_waits_for_its_future_clips() {
    let mut scene = Scene::new();
    let [a, b] = [0.0, 2.0].map(|start| scene.clip(start));
    let other = film(&mut scene.project, "other.mp4");
    let stranger = scene.clip_of(other, 4.0);
    let effect = scene.correct(a);
    scene.share(a, effect, ShareTarget::Source);
    scene.expose(a, effect, 1.0);
    let later = scene.clip(6.0);
    assert_eq!(scene.exposures(b), [1.0]);
    assert_eq!(scene.exposures(later), [1.0]);
    assert_eq!(scene.exposures(stranger), NOTHING);

    // Даже когда ни одного клипа не осталось.
    for clip in [a, b, later] {
        scene
            .project
            .delete_clip(clip, &Knowledge::default())
            .unwrap();
    }
    let returned = scene.clip(0.0);
    assert_eq!(scene.exposures(returned), [1.0]);
    let own = scene.effects(returned)[0].id();
    scene.project.remove_shared_effect(returned, own).unwrap();
    let clean = scene.clip(8.0);
    assert_eq!(scene.exposures(clean), NOTHING);
}

/// Группа из клипов одного файла становится правкой файла: второй раз она на клип не ложится.
#[test]
fn a_group_can_grow_into_the_whole_file() {
    let mut scene = Scene::new();
    let [a, b, c] = [0.0, 2.0, 4.0].map(|start| scene.clip(start));
    let effect = scene.correct(a);
    scene.share(a, effect, ShareTarget::Clips(vec![b]));
    scene.share(a, effect, ShareTarget::Source);
    scene.expose(b, scene.effects(b)[0].id(), 0.7);
    for clip in [a, b, c] {
        assert_eq!(scene.exposures(clip), [0.7]);
    }
}

#[test]
fn a_locked_track_keeps_its_picture_and_catches_up_later() {
    let mut scene = Scene::new();
    let a = scene.clip(0.0);
    let locked = scene.track;
    scene.track = scene.project.add_track(TrackKind::Video, "V2");
    let b = scene.clip(0.0);
    let effect = scene.correct(b);
    scene.share(b, effect, ShareTarget::Clips(vec![a]));
    let open = std::mem::replace(&mut scene.track, locked);
    scene.lock(true);
    scene.expose(b, effect, 1.0);
    assert_eq!(scene.exposures(a), [0.0]);
    let refused = scene
        .project
        .clone()
        .share_clip_effect(b, effect, ShareTarget::Clips(vec![a]));
    assert_eq!(refused, Err(ClipOpError::TrackLocked));
    scene.lock(false);
    scene.track = open;
    scene.expose(b, effect, 1.2);
    assert_eq!(scene.exposures(a), [1.2]);
}

#[test]
fn keys_and_places_stay_with_their_clip() {
    let mut scene = Scene::new();
    let [a, b] = [0.0, 2.0].map(|start| scene.clip(start));
    let effect = scene.correct(a);
    scene.share(a, effect, ShareTarget::Clips(vec![b]));
    let own = scene.effects(b)[0].id();
    let key = knob("exposure");
    let animated = KeyframeParameter::Effect { effect: own, key };
    let project = &mut scene.project;
    project
        .set_clip_keyframe(b, animated, seconds(0.0), 3.0)
        .unwrap();
    project
        .set_clip_keyframe(b, animated, seconds(1.0), 1.0)
        .unwrap();
    let vignette = EffectKind::from(BuiltInEffect::Vignette);
    project
        .place_clip_effect(b, vignette, EffectPlacement::First)
        .unwrap();
    scene.expose(a, effect, -0.5);
    assert!(!scene.effects(a)[0].keyframes().is_animated());
    let there = scene.effects(b);
    assert_eq!(there[1].id(), own, "место в списке прежнее");
    let at = |time| there[1].value_at(key, seconds(time)).unwrap().number();
    assert_eq!((at(0.0), at(1.0)), (Some(3.0), Some(1.0)));

    // Анимацию сняли: значение снова общее.
    let project = &mut scene.project;
    project.stop_clip_animation(b, animated, 0.25).unwrap();
    assert_eq!(scene.exposures(a), [0.25]);
}

#[test]
fn masks_are_shared_but_every_clip_moves_its_own() {
    let mut scene = Scene::new();
    let [a, b] = [0.0, 2.0].map(|start| scene.clip(start));
    let effect = scene.correct(a);
    scene.share(a, effect, ShareTarget::Clips(vec![b]));
    let add = |shape| MaskEdit::Add {
        owner: MaskOwner::Effect(effect),
        template: MaskTemplate::centered(shape, (1920.0, 1080.0)),
    };
    for shape in [MaskShape::Ellipse, MaskShape::Rectangle] {
        scene
            .project
            .edit_clip_mask(a, add(shape), &Knowledge::default())
            .unwrap();
    }
    let masks = |scene: &Scene, clip| scene.effects(clip)[0].masks().masks().to_vec();
    let shapes = |masks: &[crate::model::mask::Mask]| -> Vec<_> {
        masks.iter().map(|mask| mask.shape()).collect()
    };
    let there = masks(&scene, b);
    assert_eq!(shapes(&there), [MaskShape::Ellipse, MaskShape::Rectangle]);

    // У второго клипа вторая маска едет за лицом. Первую убрали: ключи остались у своей.
    use crate::model::mask::MaskParameter;
    let moved = KeyframeParameter::Mask {
        mask: there[1].id(),
        parameter: MaskParameter::PositionX,
    };
    let project = &mut scene.project;
    project
        .set_clip_keyframe(b, moved, Time::ZERO, 10.0)
        .unwrap();
    let first = masks(&scene, a)[0].id();
    let remove = MaskEdit::Remove { mask: first };
    scene
        .project
        .edit_clip_mask(a, remove, &Knowledge::default())
        .unwrap();
    let there = masks(&scene, b);
    assert_eq!(shapes(&there), [MaskShape::Rectangle]);
    assert!(there[0].keyframes().is_animated());
    assert!(!masks(&scene, a)[0].keyframes().is_animated());
    // Номера масок у клипов разные.
    assert_ne!(there[0].id(), masks(&scene, a)[0].id());
}

#[test]
fn new_pieces_and_copies_stay_in_the_group() {
    let mut scene = Scene::new();
    let [a, b] = [0.0, 2.0].map(|start| scene.clip(start));
    scene
        .project
        .add_shared_effect(&[a, b], EffectKind::from(BuiltInEffect::Correction))
        .unwrap();
    let right = scene.project.split_clip(a, seconds(1.0)).unwrap();
    let effect = scene.effects(b)[0].id();
    scene.expose(b, effect, 0.9);
    let clips: Vec<_> = scene.project.clips_everywhere().map(Clip::id).collect();
    assert_eq!(clips.len(), 3, "{right:?}");
    for clip in clips {
        assert_eq!(scene.exposures(clip), [0.9]);
    }
    // Всё это не меняет ничего, кроме правок.
    let style = scene.project.clip(b).unwrap().style().clone();
    assert_eq!(style, ClipStyle::default());
}

/// Скопированная правка сама по себе: иначе проба на одном плане меняла бы все прежние.
#[test]
fn pasted_effects_leave_the_group() {
    let mut scene = Scene::new();
    let [first, second, third] = [0.0, 3.0, 6.0].map(|start| scene.clip(start));
    let effect = scene.correct(first);
    scene.share(first, effect, ShareTarget::Clips(vec![first, second]));
    scene.expose(first, effect, 1.0);
    let copied = scene.project.copy_clip_fragment(&[first]).unwrap();
    scene.project.paste_clip_effects(&copied, &[third]).unwrap();
    assert_eq!(scene.exposures(third), [1.0]);
    let own = scene.effects(third)[0].id();
    scene.expose(third, own, -1.0);
    assert_eq!(scene.exposures(first), [1.0]);
    assert_eq!(scene.exposures(second), [1.0]);
}
