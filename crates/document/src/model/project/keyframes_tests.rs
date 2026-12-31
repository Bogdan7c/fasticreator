//! Анимация любой ручки клипа и её судьба при правках самого клипа.
use super::super::{ClipEdge, ClipSpec, MaskEdit, Speed, TrackKind, TrackState};
use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    creative::EffectKind,
    effects::BuiltInEffect,
    fixtures::FixtureId,
    keyframe::{Curve, CurveHandle, EasingPreset},
    mask::{MaskParameter, MaskShape, MaskTemplate},
    text::TextParameter,
    time::TimeRange,
};
use crate::test_support::{fixture_project, knob, tuned};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).expect("test time")
}

/// Клип от нуля, у которого радиус размытия идёт от 10 до 110 с мягкими краями, а
/// непрозрачность — от 0 до 100 с ровной скоростью.
fn animated() -> (Project, ClipId, KeyframeParameter) {
    let mut project = fixture_project(FixtureId::Demo);
    let id = project.tracks()[2].clips()[0].id();
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    let effect = project.add_clip_effect(id, blur).unwrap();
    let radius = KeyframeParameter::Effect {
        effect,
        key: knob("radius"),
    };
    let end = project.clip(id).unwrap().duration();
    for (parameter, from, to) in [
        (radius, 10.0, 110.0),
        (StyleParameter::Opacity.into(), 0.0, 100.0),
    ] {
        project
            .set_clip_keyframe(id, parameter, Time::ZERO, from)
            .unwrap();
        project.set_clip_keyframe(id, parameter, end, to).unwrap();
    }
    let smooth = EasingPreset::SmoothBoth.easing();
    project
        .set_clip_keyframe_easing(id, radius, Time::ZERO, smooth)
        .unwrap();
    (project, id, radius)
}

/// Значения обеих анимированных ручек в моменты проекта.
fn shown(clip: &Clip, moments: &[Time]) -> Vec<f32> {
    let parameters = clip.animated_parameters();
    assert_eq!(parameters.len(), 2);
    moments
        .iter()
        .flat_map(|at| parameters.iter().map(|item| clip.parameter_at(*item, *at)))
        .map(|value| value.expect("ручка есть у клипа").number().expect("число"))
        .collect()
}

fn assert_same(actual: &[f32], expected: &[f32]) {
    let near = |(actual, expected): (&f32, &f32)| (actual - expected).abs() < 0.05;
    assert!(
        actual.iter().zip(expected).all(near),
        "{actual:?}\n{expected:?}"
    );
}

fn moments(from: Time, to: Time) -> Vec<Time> {
    let step = (to.ticks() - from.ticks()) / 10;
    (0..=10)
        .map(|index| Time::from_ticks(from.ticks() + step * index))
        .collect()
}

#[test]
fn cutting_a_clip_never_changes_what_is_seen() {
    let (mut project, id, _) = animated();
    let clip = project.clip(id).unwrap().clone();
    let cut = Time::from_ticks(clip.start().ticks() + clip.duration().ticks() / 3);
    let (left, right) = (moments(clip.start(), cut), moments(cut, clip.end()));
    let (seen_left, seen_right) = (shown(&clip, &left), shown(&clip, &right));

    let second = project.split_clip(id, cut).unwrap();
    assert_same(&shown(project.clip(id).unwrap(), &left), &seen_left);
    assert_same(&shown(project.clip(second).unwrap(), &right), &seen_right);
    // Обрезка края — то же самое, что разрез без одной из частей.
    let middle = Time::from_ticks((cut.ticks() + clip.end().ticks()) / 2);
    let kept = moments(middle, clip.end());
    let seen = shown(&clip, &kept);
    project.trim_clip(second, ClipEdge::Start, middle).unwrap();
    assert_same(&shown(project.clip(second).unwrap(), &kept), &seen);
}

#[test]
fn animation_stretches_with_the_speed() {
    let (mut project, id, _) = animated();
    let clip = project.clip(id).unwrap().clone();
    let before = shown(&clip, &moments(clip.start(), clip.end()));
    let half = Speed::from_multiplier(2.0).unwrap();
    project.set_clip_speed(id, half.into()).unwrap();
    let faster = project.clip(id).unwrap();
    assert!(faster.duration() < clip.duration());
    assert_same(
        &shown(faster, &moments(faster.start(), faster.end())),
        &before,
    );
}

#[test]
fn copied_clip_animates_its_own_effect() {
    let (mut project, id, radius) = animated();
    let clip = project.clip(id).unwrap().clone();
    let cut = Time::from_ticks(clip.start().ticks() + clip.duration().ticks() / 2);
    let second = project.split_clip(id, cut).unwrap();
    let parameters = project.clip(second).unwrap().animated_parameters();
    let own = parameters[1];
    assert_ne!(own, radius, "у копии эффекта свой номер");
    // Правка копии не трогает первую часть.
    let before = project.clip(id).unwrap().clone();
    project
        .set_clip_keyframe(second, own, Time::ZERO, 200.0)
        .unwrap();
    assert_eq!(*project.clip(id).unwrap(), before);
}

#[test]
fn a_still_frame_keeps_the_seen_values_and_no_animation() {
    let (mut project, id, _) = animated();
    let clip = project.clip(id).unwrap().clone();
    let at = Time::from_ticks(clip.start().ticks() + clip.duration().ticks() / 3);
    let mut frozen = clip.clone();
    frozen.freeze_animation(clip.local_time(at));
    assert!(!frozen.is_animated());
    let seen = shown(&clip, &[at]);
    assert_eq!(frozen.style().opacity, seen[0]);
    let effect = &frozen.effects().instances()[0];
    assert_eq!(
        effect.value_at(knob("radius"), Time::ZERO),
        Some(seen[1].into())
    );
    // Команда стоп-кадра пользуется этим же.
    assert!(!project.clips_animated_after_freeze(id, at));
}

impl Project {
    fn clips_animated_after_freeze(&mut self, id: ClipId, at: Time) -> bool {
        let links = crate::model::project::LinkPolicy::IgnoreLinks;
        let frozen = self.freeze_frame(id, at, seconds(1.0), links).unwrap();
        self.clip(frozen).unwrap().is_animated()
    }
}

/// Последний ключ убран: ручка остаётся там, где стоял он, а не прыгает к старому числу.
#[test]
fn the_last_key_leaves_its_value_behind() {
    let (mut project, id, radius) = animated();
    let end = project.clip(id).unwrap().duration();
    for parameter in [radius, StyleParameter::Opacity.into()] {
        project.delete_clip_keyframe(id, parameter, end).unwrap();
        project
            .set_clip_keyframe(id, parameter, Time::ZERO, 70.0)
            .unwrap();
        project
            .delete_clip_keyframe(id, parameter, Time::ZERO)
            .unwrap();
        let clip = project.clip(id).unwrap();
        assert_eq!(clip.keyframe_track(parameter), None);
        assert_eq!(
            clip.parameter_at(parameter, clip.start()),
            Some(70.0.into())
        );
    }
}

#[test]
fn stopping_animation_leaves_the_named_value() {
    let (mut project, id, radius) = animated();
    project.stop_clip_animation(id, radius, 33.0).unwrap();
    let clip = project.clip(id).unwrap();
    assert_eq!(clip.keyframe_track(radius), None);
    assert_eq!(clip.parameter_at(radius, clip.end()), Some(33.0.into()));
    assert!(clip.is_animated(), "соседняя ручка осталась анимированной");
    let refused = project.stop_clip_animation(id, radius, 1.0);
    assert_eq!(
        refused,
        Err(ClipOpError::Keyframe(KeyframeError::KeyNotFound))
    );
}

#[test]
fn refused_edits_change_nothing() {
    let (mut project, id, radius) = animated();
    let clip = project.clip(id).unwrap().clone();
    let late = Time::from_ticks(clip.duration().ticks() + 1);
    let KeyframeParameter::Effect { effect, .. } = radius else {
        panic!("радиус — ручка эффекта")
    };
    let unknown = KeyframeParameter::Effect {
        effect,
        key: knob("missing"),
    };
    for (parameter, at, value, reason) in [
        (radius, late, 1.0, KeyframeError::OutsideClip),
        (
            radius,
            Time::from_ticks(-1),
            1.0,
            KeyframeError::NegativeTime,
        ),
        (radius, Time::ZERO, f32::NAN, KeyframeError::NotFiniteValue),
        (
            unknown,
            Time::ZERO,
            1.0,
            KeyframeError::ParameterNotAnimated,
        ),
    ] {
        assert_eq!(
            project.set_clip_keyframe(id, parameter, at, value),
            Err(ClipOpError::Keyframe(reason))
        );
    }
    assert_eq!(*project.clip(id).unwrap(), clip);
    // За предел ручки ключ не выходит.
    project
        .set_clip_keyframe(id, radius, Time::ZERO, 9000.0)
        .unwrap();
    let shown = project.clip(id).unwrap().parameter_at(radius, clip.start());
    assert_eq!(shown, Some(1000.0.into()));

    let track = project.track_of_clip(id).unwrap().id();
    let lock = TrackState::Lock(true);
    project.set_track_state(track, lock).unwrap();
    assert_eq!(
        project.set_clip_keyframe(id, radius, Time::ZERO, 1.0),
        Err(ClipOpError::TrackLocked)
    );
}

/// Другой эффект на том же месте не наследует ключи чужих ручек.
#[test]
fn replacing_the_effect_drops_keys_of_the_old_one() {
    let (mut project, id, radius) = animated();
    let KeyframeParameter::Effect { effect, .. } = radius else {
        panic!("радиус — ручка эффекта")
    };
    let kind = |effect, key, value| tuned(effect, key, value);
    let same = kind(BuiltInEffect::GaussianBlur, "radius", 5.0);
    project.set_clip_effect_kind(id, effect, same).unwrap();
    assert!(project.clip(id).unwrap().keyframe_track(radius).is_some());
    let other = kind(BuiltInEffect::Tint, "strength", 5.0);
    project.set_clip_effect_kind(id, effect, other).unwrap();
    assert!(project.clip(id).unwrap().keyframe_track(radius).is_none());
}

/// Кривая с проскоком уводит ход ключей за предел, а сама ручка за него не выходит. Правило одно
/// для клипа, эффекта, маски и титра: считает их одно и то же место.
#[test]
fn no_kind_of_knob_leaves_its_limits_on_the_way() {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let clip = project
        .add_clip(track, ClipSpec::text("Limits", "Limits", range))
        .unwrap();
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    let effect = project.add_clip_effect(clip, blur).unwrap();
    let template = MaskTemplate::centered(MaskShape::Ellipse, (200.0, 200.0));
    project
        .edit_clip_mask(
            clip,
            MaskEdit::Add {
                owner: MaskOwner::Clip,
                template,
            },
            &Knowledge::default(),
        )
        .unwrap();
    let mask = project
        .clip(clip)
        .unwrap()
        .all_masks()
        .next()
        .unwrap()
        .1
        .id();
    let end = project.clip(clip).unwrap().duration();
    // Предел сверху у каждой ручки свой; ноль — предел снизу у всех четырёх.
    let knobs = [
        (StyleParameter::Opacity.into(), 100.0),
        (
            KeyframeParameter::Effect {
                effect,
                key: knob("radius"),
            },
            1_000.0,
        ),
        (
            KeyframeParameter::Mask {
                mask,
                parameter: MaskParameter::Feather,
            },
            2_000.0,
        ),
        (KeyframeParameter::Text(TextParameter::Blur), 200.0),
    ];
    let far = |time, value| CurveHandle::new(time, value).unwrap();
    let overshoot = Easing::Curve(Curve {
        start: far(0.3, -0.8),
        finish: far(0.7, 1.8),
    });
    for (parameter, most) in knobs {
        project
            .set_clip_keyframe(clip, parameter, Time::ZERO, 0.0)
            .unwrap();
        project
            .set_clip_keyframe(clip, parameter, end, most)
            .unwrap();
        project
            .set_clip_keyframe_easing(clip, parameter, Time::ZERO, overshoot)
            .unwrap();
        let clip = project.clip(clip).unwrap();
        let shown: Vec<f32> = (0..=40)
            .map(|step| Time::from_ticks(end.ticks() * step / 40))
            .map(|at| clip.parameter_at(parameter, at).unwrap().number().unwrap())
            .collect();
        assert!(
            shown.iter().all(|value| (0.0..=most).contains(value)),
            "{parameter:?}: {shown:?}"
        );
        // Кривая и правда упёрлась в оба предела, а не прошла внутри.
        let touches = |edge: f32| shown[1..40].contains(&edge);
        assert!(touches(0.0) && touches(most), "{parameter:?}: {shown:?}");
    }
}

/// Ключ зовут по времени от начала клипа. Он остаётся собой, пока на этом времени не оказался другой.
#[test]
fn a_key_is_the_same_until_another_stands_in_its_place() {
    let (mut project, id, _) = animated();
    let opacity = KeyframeParameter::from(StyleParameter::Opacity);
    let (first, second) = (seconds(0.5), seconds(1.0));
    for (at, value) in [(first, 40.0), (second, 80.0)] {
        project.set_clip_keyframe(id, opacity, at, value).unwrap();
    }
    let was = project.clip(id).unwrap().clone();
    let keeps = |change: fn(&mut Project, ClipId, Time), at| {
        let mut project = project.clone();
        change(&mut project, id, was.start());
        project.clip(id).unwrap().keeps_keys(&was, &[(opacity, at)])
    };
    const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);
    let same: [fn(&mut Project, ClipId, Time); 3] = [
        |_, _, _| {},
        // Значение поменяли, а стоит он там же.
        |project, id, _| {
            let done = project.set_clip_keyframe(id, OPACITY, seconds(1.0), 15.0);
            assert_eq!(done, Ok(EditOutcome::Changed));
        },
        // Соседа убрали.
        |project, id, _| {
            project
                .delete_clip_keyframe(id, OPACITY, seconds(0.5))
                .unwrap();
        },
    ];
    for (road, change) in same.into_iter().enumerate() {
        assert!(keeps(change, second), "дорога {road}");
    }
    let other: [fn(&mut Project, ClipId, Time); 3] = [
        |project, id, _| {
            project
                .delete_clip_keyframe(id, OPACITY, seconds(1.0))
                .unwrap();
        },
        // На место первого встал второй: у него другое значение.
        |project, id, _| {
            project
                .delete_clip_keyframe(id, OPACITY, seconds(0.5))
                .unwrap();
            let keys = [(OPACITY, seconds(1.0))];
            let by = TimeShift::between(seconds(1.0), seconds(0.5));
            project.move_clip_keyframes(id, &keys, by).unwrap();
        },
        |project, id, start| {
            let at = start.checked_add(seconds(0.5)).unwrap();
            project.trim_clip(id, ClipEdge::Start, at).unwrap();
        },
    ];
    for (road, change) in other.into_iter().enumerate() {
        let at = if road == 0 { second } else { first };
        assert!(!keeps(change, at), "дорога {road}");
    }
    let blur = project.clip(id).unwrap().animated_parameters();
    let mut all: Vec<_> = blur.into_iter().map(|own| (own, Time::ZERO)).collect();
    assert!(was.keeps_keys(&was, &all));
    // Одного из названных там нет — набор уже не тот.
    all.push((opacity, seconds(0.7)));
    assert!(!was.keeps_keys(&was, &all));
}

/// Ключи с одним значением различить нечем: стоит переехать хоть одному, и названный уже не узнать.
#[test]
fn a_key_among_equal_ones_is_lost_when_any_of_them_moves() {
    let (mut project, id, _) = animated();
    let opacity = KeyframeParameter::from(StyleParameter::Opacity);
    let [first, second, third] = [1.0, 1.5, 2.0].map(seconds);
    for (at, value) in [(first, 40.0), (second, 40.0), (third, 80.0)] {
        project.set_clip_keyframe(id, opacity, at, value).unwrap();
    }
    let was = project.clip(id).unwrap().clone();
    let keeps = |change: fn(&mut Project, ClipId), at| {
        let mut project = project.clone();
        change(&mut project, id);
        project.clip(id).unwrap().keeps_keys(&was, &[(opacity, at)])
    };
    const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);
    // Оба одинаковых уехали на шаг раньше: на время первого встал второй.
    let shifted: fn(&mut Project, ClipId) = |project, id| {
        let keys = [(OPACITY, seconds(1.0)), (OPACITY, seconds(1.5))];
        let by = TimeShift::between(seconds(1.0), seconds(0.5));
        project.move_clip_keyframes(id, &keys, by).unwrap();
    };
    assert!(!keeps(shifted, first), "сдвиг");
    // Одинакового соседа убрали: сказать, кто из двоих остался, нельзя.
    let removed: fn(&mut Project, ClipId) = |project, id| {
        project
            .delete_clip_keyframe(id, OPACITY, seconds(1.5))
            .unwrap();
    };
    assert!(!keeps(removed, first), "убрали двойника");
    // Значения поменяли местами: время ни у кого не менялось, а названный переехал.
    let swapped: fn(&mut Project, ClipId) = |project, id| {
        for (at, value) in [(1.5, 80.0), (2.0, 40.0)] {
            project
                .set_clip_keyframe(id, OPACITY, seconds(at), value)
                .unwrap();
        }
    };
    assert!(!keeps(swapped, third), "обмен");
    // Непохожий сосед двойникам не мешает, а к непохожему не мешают двойники.
    assert!(keeps(shifted, third), "непохожий остался на месте");
    let added: fn(&mut Project, ClipId) = |project, id| {
        project
            .set_clip_keyframe(id, OPACITY, seconds(0.5), 40.0)
            .unwrap();
    };
    assert!(keeps(added, first), "поставили ещё один такой же");
}
