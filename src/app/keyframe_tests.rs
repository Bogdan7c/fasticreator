//! Анимация ручек в настоящем окне: ромбики, стрелки, дорожки ключей и меню плавности.

use super::editing_tests::{PRIMARY, Window};
use crate::editor::{EditorAction, EditorCommand};
use crate::model::creative::EffectKind;
use crate::model::effects::BuiltInEffect;
use crate::model::ids::{ClipId, EffectId};
use crate::model::keyframe::{Easing, EasingPreset, KeyframeParameter, StyleParameter};
use crate::model::project::Clip;
use crate::model::time::Time;
use crate::test_support::knob;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;

const SECONDARY: PointerButton = PointerButton::Secondary;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Окно с выделенным клипом, на котором лежит размытие. Инспектор виден целиком.
fn blurred() -> (Window, ClipId, EffectId) {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1360.0, 1500.0));
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    window.app().add_effect_to_selection(blur);
    window.settle();
    let effect = shown_clip(&window, clip).effects().instances()[0].id();
    (window, clip, effect)
}

fn shown_clip(window: &Window, clip: ClipId) -> &Clip {
    window.harness.state().document().clip(clip).unwrap()
}

fn command(window: &mut Window, command: EditorCommand) {
    let action = EditorAction::Command(command);
    window.app().apply_actions(vec![action]);
    window.settle();
}

fn keys(window: &Window, clip: ClipId, parameter: KeyframeParameter) -> Vec<(f64, f32)> {
    let track = shown_clip(window, clip).keyframe_track(parameter);
    let keys = track.map(|track| track.keys()).unwrap_or_default();
    keys.iter()
        .map(|key| (key.at.as_secs_f64(), key.value.expect("число")))
        .collect()
}

fn center(window: &Window, label: &str) -> Pos2 {
    window.harness.get_by_label(label).rect().center()
}

fn slide(window: &mut Window, name: &str, share: f32) {
    let role = egui::accesskit::Role::Slider;
    let track = window.harness.get_by_role_and_label(role, name).rect();
    let at = Pos2::new(track.left() + track.width() * share, track.center().y);
    window.click_at(at, PRIMARY, Modifiers::NONE);
}

/// Весь путь человека: ромбик, другой кадр, ползунок — и ручка эффекта анимирована.
#[test]
fn an_effect_knob_is_animated_with_a_diamond_and_a_slider() {
    let (mut window, clip, effect) = blurred();
    let radius = KeyframeParameter::Effect {
        effect,
        key: knob("radius"),
    };
    window.seek(1.0);
    window.click("Add Gaussian blur: Radius keyframe at the playhead");
    assert_eq!(keys(&window, clip, radius), [(1.0, 20.0)]);
    window.seek(3.0);
    slide(&mut window, "Radius", 0.7);
    let animated = keys(&window, clip, radius);
    assert_eq!(animated.len(), 2, "ползунок поставил ключ сам");
    assert_eq!(animated[1].0, 3.0);
    let end = animated[1].1;
    assert!(end > 100.0);
    // Между ключами инспектор показывает, что видно на кадре.
    window.seek(2.0);
    // Половину поле округляет так же, как печать числа без дробей.
    let middle = format!("{:.0}", (20.0 + end) / 2.0);
    assert!(
        window
            .harness
            .query_all_by_label_contains(&middle)
            .next()
            .is_some()
            || window.harness.query_all_by_value(&middle).next().is_some(),
        "в поле должно быть {middle}"
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(keys(&window, clip, radius), [(1.0, 20.0)]);
}

#[test]
fn arrows_lead_to_the_neighbouring_keys() {
    let (mut window, clip, _) = blurred();
    for at in [1.0, 3.0, 5.0] {
        let set = EditorCommand::SetClipKeyframe {
            clip,
            parameter: StyleParameter::Rotation.into(),
            at: seconds(at),
            value: (at as f32).into(),
        };
        command(&mut window, set);
    }
    window.open_inspector_tab("Video");
    let playhead = |window: &mut Window| window.app().state.player.playhead().as_secs_f64();
    window.seek(3.0);
    window.click("Next Rotation keyframe");
    assert_eq!(playhead(&mut window), 5.0);
    let next = window.harness.query_by_label("Next Rotation keyframe");
    assert!(next.is_none(), "за последним ключом идти некуда");
    window.click("Previous Rotation keyframe");
    window.click("Previous Rotation keyframe");
    assert_eq!(playhead(&mut window), 1.0);
}

/// Клип с двумя ключами размытия и раскрытыми дорожками.
fn with_lanes() -> (Window, ClipId, KeyframeParameter) {
    let (mut window, clip, effect) = blurred();
    let radius = KeyframeParameter::Effect {
        effect,
        key: knob("radius"),
    };
    for (at, value) in [(1.0, 0.0), (3.0, 100.0)] {
        let set = EditorCommand::SetClipKeyframe {
            clip,
            parameter: radius,
            at: seconds(at),
            value: value.into(),
        };
        command(&mut window, set);
    }
    window.app().state.timeline.keys.toggle();
    window.settle();
    (window, clip, radius)
}

fn easing(window: &Window, clip: ClipId, parameter: KeyframeParameter) -> Easing {
    let track = shown_clip(window, clip).keyframe_track(parameter).unwrap();
    track.keys()[0].easing
}

const SEGMENT: &str = "Easing: Gaussian blur: Radius from 1.00 s";

/// Готовая плавность выбирается щелчком по отрезку, меню остаётся открытым, а график тянут
/// мышкой. Одно движение руки — одна отмена.
#[test]
fn easing_is_chosen_and_then_shaped_by_hand() {
    let (mut window, clip, radius) = with_lanes();
    let segment = center(&window, SEGMENT);
    window.click_at(segment, PRIMARY, Modifiers::NONE);
    window.click("Smooth start and finish");
    let smooth = EasingPreset::SmoothBoth.easing();
    assert_eq!(easing(&window, clip, radius), smooth);

    let handle = center(&window, "Curve start handle");
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(Event::PointerMoved(handle));
    window.settle();
    window.harness.event(button(handle, true));
    window.settle();
    let mut hand = handle;
    for _ in 0..4 {
        hand += Vec2::new(-6.0, -9.0);
        window.harness.event(Event::PointerMoved(hand));
        window.settle();
    }
    window.harness.event(button(hand, false));
    window.settle();
    let Easing::Curve(curve) = easing(&window, clip, radius) else {
        panic!("ход стал скачком")
    };
    assert!(
        curve.start.time() < 0.42 && curve.start.value() > 0.2,
        "{curve:?}"
    );
    let under_hand = center(&window, "Curve start handle");
    assert!(under_hand.distance(hand) < 1.5, "точка идёт за рукой");
    let finish = match smooth {
        Easing::Curve(curve) => curve.finish,
        Easing::Hold | Easing::Spring(_) => panic!("плавный ход — кривая"),
    };
    assert_eq!(curve.finish, finish, "вторая точка стояла на месте");

    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(easing(&window, clip, radius), smooth);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(easing(&window, clip, radius), Easing::default());
}

#[test]
fn a_key_menu_deletes_one_key_or_the_whole_animation() {
    let (mut window, clip, radius) = with_lanes();
    let last = center(&window, "Keyframe: Gaussian blur: Radius at 3.00 s");
    window.click_at(last, SECONDARY, Modifiers::NONE);
    window.click("Delete keyframe");
    assert_eq!(keys(&window, clip, radius), [(1.0, 0.0)]);
    window.press(Modifiers::CTRL, Key::Z);
    window.seek(2.0);
    let first = center(&window, "Keyframe: Gaussian blur: Radius at 1.00 s");
    window.click_at(first, SECONDARY, Modifiers::NONE);
    window.click("Remove all keyframes");
    assert_eq!(keys(&window, clip, radius), []);
    let shown = shown_clip(&window, clip).parameter_at(radius, seconds(7.0));
    assert_eq!(shown, Some(50.0.into()), "осталось то, что было на курсоре");
}

/// На закрытой дорожке ключи и плавность только видны.
#[test]
fn a_locked_track_keeps_its_easing() {
    let (mut window, clip, radius) = with_lanes();
    let document = window.app().document();
    let track = document.track_of_clip(clip).unwrap().id();
    let lock = EditorCommand::SetTrackState {
        track,
        state: crate::model::project::TrackState::Lock(true),
    };
    command(&mut window, lock);
    let segment = center(&window, SEGMENT);
    window.click_at(segment, PRIMARY, Modifiers::NONE);
    let row = window.harness.query_by_label("Smooth start");
    assert!(row.is_none(), "меню не открылось");
    assert_eq!(easing(&window, clip, radius), Easing::default());
}

/// Дорожек больше, чем помещается: последняя доступна прокруткой, а не сжата в нитку.
#[test]
fn extra_lanes_scroll_instead_of_shrinking() {
    let (mut window, clip, _) = with_lanes();
    for parameter in StyleParameter::ALL {
        let set = EditorCommand::SetClipKeyframe {
            clip,
            parameter: parameter.into(),
            at: seconds(2.0),
            value: 50.0.into(),
        };
        command(&mut window, set);
    }
    let first = center(&window, "Keyframe: Position X at 2.00 s");
    let last = "Keyframe: Gaussian blur: Radius at 1.00 s";
    assert!(window.harness.query_by_label(last).is_none());
    window.harness.event(Event::PointerMoved(first));
    window.harness.step();
    window.harness.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: Vec2::new(0.0, -900.0),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
    });
    for _ in 0..20 {
        window.harness.step();
    }
    assert!(window.harness.query_by_label(last).is_some());
}
