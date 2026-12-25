//! Ручки незнакомого эффекта в настоящем окне: каждый вид настраивается, попадает в документ
//! и доходит до движка.

use super::compound_tests::double_click;
use super::editing_tests::{PRIMARY, Window};
use crate::model::creative::EffectInstance;
use crate::model::ids::ClipId;
use crate::model::keyframe::KeyframeParameter;
use crate::test_support::{knob, sample_effect};
use egui::{Event, Key, Modifiers, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use media_engine::timeline::VideoEffect;
use property::KnobValue;

/// Окно с выделенным клипом, на котором лежит эффект со всеми видами ручек.
fn flared() -> (Window, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1360.0, 1700.0));
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.app().add_effect_to_selection(sample_effect());
    window.settle();
    window.app().wait_for_effect_trials();
    window.settle();
    (window, clip)
}

fn effect(window: &Window, clip: ClipId) -> &EffectInstance {
    let document = window.harness.state().document();
    &document.clip(clip).unwrap().effects().instances()[0]
}

fn value(window: &Window, clip: ClipId, name: &str) -> KnobValue {
    let at = crate::model::time::Time::ZERO;
    effect(window, clip).value_at(knob(name), at).unwrap()
}

fn switch(window: &mut Window, label: &str) {
    let switch = window.harness.get_by_role_and_label(Role::CheckBox, label);
    let at = switch.rect().center();
    window.click_at(at, PRIMARY, Modifiers::NONE);
}

/// `label` — имя поля вместе с тем, что в нём стоит.
fn field(window: &mut Window, label: &str, typed: &str) {
    let field = window.harness.get_by_label(label).rect();
    window.click_at(field.center(), PRIMARY, Modifiers::NONE);
    window.press(Modifiers::CTRL, Key::A);
    window.harness.event(Event::Text(typed.into()));
    window.press(Modifiers::NONE, Key::Enter);
}

#[test]
fn every_kind_of_knob_is_adjusted_and_reaches_the_engine() {
    let (mut window, clip) = flared();
    assert!(window.harness.query_by_label("Soften blades").is_none());
    let list = window.harness.get_by_value("Round").rect().center();
    window.click_at(list, PRIMARY, Modifiers::NONE);
    window.click("Blades");
    let blades = KnobValue::Choice(knob("blades"));
    assert_eq!(value(&window, clip, "shape"), blades);

    // Зависимые ручки появились вслед за выбором.
    switch(&mut window, "Soften blades");
    assert_eq!(value(&window, clip, "soften"), KnobValue::Flag(true));
    assert!(
        window
            .harness
            .query_all_by_label("Roundness")
            .next()
            .is_some()
    );

    // Поле принимает больше, чем показывает ползунок.
    field(&mut window, "Length: 40%", "300");
    assert_eq!(value(&window, clip, "length"), KnobValue::Number(300.0));

    field(&mut window, "Center X: 50%", "25");
    let center = KnobValue::Vector2([0.25, 0.5]);
    assert_eq!(value(&window, clip, "center"), center);

    window.click("New variation");
    let seed = value(&window, clip, "seed");
    assert_ne!(seed, KnobValue::Number(0.0));

    let playback = window.harness.state().fake_playback();
    let timeline = playback.state().timeline.clone();
    let shown = timeline.visual_clip(clip.value()).unwrap();
    let effects = shown.effects.at(shown.range.start);
    let VideoEffect::Catalog { settings, .. } = &effects[0].effect else {
        panic!("эффект каталога дошёл до движка чем-то другим: {effects:?}");
    };
    for (name, expected) in [("shape", blades), ("center", center), ("seed", seed)] {
        assert_eq!(settings.value(knob(name)), Some(&expected), "{name}");
    }

    // Каждое действие — своя запись истории.
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(value(&window, clip, "seed"), KnobValue::Number(0.0));
    assert_eq!(
        value(&window, clip, "center"),
        KnobValue::Vector2([0.25, 0.5])
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(
        value(&window, clip, "center"),
        KnobValue::Vector2([0.5, 0.5])
    );
}

/// Двойной щелчок по числу привычен не меньше одиночного: знак и дробь старого числа
/// не должны приписаться к новому.
#[test]
fn a_double_click_replaces_the_whole_number() {
    // Дольше двойного порога двойного щелчка из помощника: кадр теста длится четверть секунды.
    const PAUSE_FRAMES: usize = 20;
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    let rotation = |window: &Window| {
        let document = window.harness.state().document();
        document.clip(clip).unwrap().style().rotation
    };
    for (before, typed) in [("0°", "-128.5"), ("-128.5°", "-88"), ("-88°", "15")] {
        // Пауза: иначе щелчки соседних заходов сложились бы в тройной, а он выделяет всю строку.
        for _ in 0..PAUSE_FRAMES {
            window.harness.step();
        }
        let name = format!("Rotation: {before}");
        let field = window.harness.get_by_label(&name).rect().center();
        double_click(&mut window, field);
        window.harness.event(Event::Text(typed.into()));
        window.press(Modifiers::NONE, Key::Enter);
        assert_eq!(rotation(&window), typed.parse::<f32>().unwrap());
    }
}

#[test]
fn a_switch_is_animated_like_a_number() {
    let (mut window, clip) = flared();
    let list = window.harness.get_by_value("Round").rect().center();
    window.click_at(list, PRIMARY, Modifiers::NONE);
    window.click("Blades");
    window.seek(1.0);
    window.click("Add Anamorphic flare: Soften blades keyframe at the playhead");
    window.seek(3.0);
    switch(&mut window, "Soften blades");
    let parameter = KeyframeParameter::Effect {
        effect: effect(&window, clip).id(),
        key: knob("soften"),
    };
    let document = window.harness.state().document();
    let track = document.clip(clip).unwrap().keyframe_track(parameter);
    assert_eq!(track.unwrap().keys().len(), 2);
}

#[test]
fn a_group_folds_and_stays_folded() {
    let (mut window, _) = flared();
    let is_shown = |window: &Window| window.harness.query_all_by_label("Length").next().is_some();
    assert!(is_shown(&window));
    window.click("Hide Streak settings");
    assert!(!is_shown(&window));
    window.seek(2.0);
    assert!(!is_shown(&window));
    window.click("Show Streak settings");
    assert!(is_shown(&window));
}
