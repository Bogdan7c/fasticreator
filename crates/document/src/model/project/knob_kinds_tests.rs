//! Ключи у ручек, которые не числа: цвет, место в кадре, список, переключатель.
use super::*;
use crate::model::{
    fixtures::FixtureId,
    ids::EffectId,
    keyframe::{EasingPreset, KeyframeError},
};
use crate::test_support::{fixture_project, knob, sample_effect};

struct Sample {
    project: Project,
    clip: ClipId,
    effect: EffectId,
}

impl Sample {
    fn new() -> Self {
        let mut project = fixture_project(FixtureId::Demo);
        let clip = project.tracks()[2].clips()[0].id();
        let effect = project.add_clip_effect(clip, sample_effect()).unwrap();
        Self {
            project,
            clip,
            effect,
        }
    }

    fn clip(&self) -> &Clip {
        self.project.clip(self.clip).unwrap()
    }

    fn parameter(&self, name: &str) -> KeyframeParameter {
        KeyframeParameter::Effect {
            effect: self.effect,
            key: knob(name),
        }
    }

    /// Два ключа по краям клипа.
    fn animate(&mut self, name: &str, ends: [KnobValue; 2]) {
        let parameter = self.parameter(name);
        let moments = [Time::ZERO, self.clip().duration()];
        for (at, value) in moments.into_iter().zip(ends) {
            self.project
                .set_clip_keyframe(self.clip, parameter, at, value)
                .unwrap();
        }
    }

    /// Значение ручки на доле `share` клипа.
    fn shown(&self, name: &str, share: f64) -> KnobValue {
        let clip = self.clip();
        let ahead = clip.duration().as_secs_f64() * share;
        let at = clip.start().ticks() + Time::try_from_secs_f64(ahead).unwrap().ticks();
        let at = Time::from_ticks(at);
        clip.parameter_at(self.parameter(name), at).unwrap()
    }
}

#[test]
fn a_color_and_a_point_travel_between_keys() {
    let mut sample = Sample::new();
    let [dark, bright] = [[0.0, 0.0, 0.0, 1.0], [2.0, 1.0, 0.5, 1.0]].map(KnobValue::Color);
    let [left, right] = [[0.0, 0.5], [1.0, 0.5]].map(KnobValue::Vector2);
    sample.animate("tint", [dark, bright]);
    sample.animate("center", [left, right]);
    let KnobValue::Color(half) = sample.shown("tint", 0.5) else {
        panic!("цвет остаётся цветом");
    };
    for (shown, expected) in half.into_iter().zip([1.0, 0.5, 0.25, 1.0]) {
        assert!((shown - expected).abs() < 1e-3, "{half:?}");
    }
    let KnobValue::Vector2(half) = sample.shown("center", 0.5) else {
        panic!("место остаётся местом");
    };
    assert!((half[0] - 0.5).abs() < 1e-3 && half[1] == 0.5, "{half:?}");
    // Высоты на дорожке у цвета нет, но сами ключи видны.
    let keys = sample.clip().keyframe_track(sample.parameter("tint"));
    let heights: Vec<_> = keys.unwrap().keys().iter().map(|key| key.value).collect();
    assert_eq!(heights, [None, None]);
}

#[test]
fn a_choice_and_a_switch_hold_until_the_next_key() {
    let mut sample = Sample::new();
    let shapes = ["round", "blades"].map(|name| KnobValue::Choice(knob(name)));
    sample.animate("shape", shapes.clone());
    sample.animate("soften", [false, true].map(KnobValue::Flag));
    for share in [0.1, 0.5, 0.95] {
        assert_eq!(sample.shown("shape", share), shapes[0]);
        assert_eq!(sample.shown("soften", share), KnobValue::Flag(false));
    }
    assert_eq!(sample.shown("shape", 1.0), shapes[1]);

    let shape = sample.parameter("shape");
    assert!(!sample.clip().changes_smoothly(shape));
    let smooth = EasingPreset::SmoothBoth.easing();
    let refused = sample
        .project
        .set_clip_keyframe_easing(sample.clip, shape, Time::ZERO, smooth);
    assert!(refused.is_err(), "плавно сменить вариант нельзя");
}

/// Разрез посреди отрезка не придумывает новых значений и сохраняет вид обеих половин.
#[test]
fn a_cut_keeps_every_kind_of_value() {
    let mut sample = Sample::new();
    let shapes = ["round", "blades"].map(|name| KnobValue::Choice(knob(name)));
    sample.animate("shape", shapes.clone());
    let ends = [[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]].map(KnobValue::Color);
    sample.animate("tint", ends);
    let before = sample.shown("tint", 0.75);
    let (start, length) = (sample.clip().start(), sample.clip().duration());
    let middle = Time::from_ticks(start.ticks() + length.ticks() / 2);
    let right = sample.project.split_clip(sample.clip, middle).unwrap();

    assert_eq!(sample.shown("shape", 0.9), shapes[0]);
    let right = sample.project.clip(right).unwrap();
    let effect = right.effects().instances()[0].id();
    let shown = |name: &str, share: f64| {
        let ahead = (right.duration().ticks() as f64 * share) as i64;
        let parameter = KeyframeParameter::Effect {
            effect,
            key: knob(name),
        };
        let at = Time::from_ticks(right.start().ticks() + ahead);
        right.parameter_at(parameter, at).unwrap()
    };
    assert_eq!(shown("shape", 0.9), shapes[0]);
    assert_eq!(shown("shape", 1.0), shapes[1]);
    let (KnobValue::Color(before), KnobValue::Color(after)) = (before, shown("tint", 0.5)) else {
        panic!("цвет остаётся цветом");
    };
    assert!((before[0] - after[0]).abs() < 1e-3, "{before:?} {after:?}");
}

#[test]
fn a_value_of_another_kind_is_refused() {
    let mut sample = Sample::new();
    let before = sample.project.clone();
    for (name, value) in [
        ("tint", KnobValue::Number(1.0)),
        ("shape", KnobValue::Choice(knob("star"))),
        ("length", KnobValue::Flag(true)),
        ("missing", KnobValue::Number(1.0)),
    ] {
        let parameter = sample.parameter(name);
        let result = sample
            .project
            .set_clip_keyframe(sample.clip, parameter, Time::ZERO, value);
        let refusal = ClipOpError::Keyframe(KeyframeError::ParameterNotAnimated);
        assert_eq!(result, Err(refusal), "{name}");
    }
    assert!(sample.project == before);
}
