//! Круги цветокоррекции в живом окне: мышь доводит цвет до документа, отмена возвращает его.
use super::{
    editing_tests::{PRIMARY, Window},
    random_edits_tests::drag,
    shape_knob_tests::{editor, value, window_with},
};
use crate::{model::ids::ClipId, test_support::knob, workspace::scopes::ScopeKind};
use effect_catalog::KnobValue;
use egui::{Event, Key, Modifiers, Vec2, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable as _;

/// В таком окне все четыре круга видны сразу.
const TALL: Vec2 = vec2(1600.0, 1100.0);
/// А в таком — только один.
const LOW: Vec2 = vec2(1280.0, 560.0);

fn corrected(size: Vec2) -> (Window, ClipId) {
    let (mut window, clip) = window_with("correction");
    window.harness.set_size(size);
    window.settle();
    (window, clip)
}

fn wheel(window: &Window, clip: ClipId, name: &str) -> [f32; 3] {
    let KnobValue::Vector3(wheel) = value(window, clip, name) else {
        panic!("круг — три числа");
    };
    wheel
}

#[test]
fn a_wheel_is_dragged_from_anywhere_and_undone_in_one_step() {
    let (mut window, clip) = corrected(TALL);
    let disc = editor(&mut window, "Shadows color");
    // Взялись не за точку: цвет сдвигается на путь мыши, а не прыгает к ней.
    let start = disc.center() + vec2(-20.0, 15.0);
    let path = [start + vec2(12.0, -4.0), start + vec2(24.0, -12.0)];
    drag(&mut window, start, &path, Modifiers::NONE);
    let [blue, red, stops] = wheel(&window, clip, "shadows");
    assert!(blue > 0.3 && red > 0.15 && blue > red, "{blue} {red}");
    assert_eq!(stops, 0.0);
    assert_eq!(wheel(&window, clip, "highlights"), [0.0; 3]);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(wheel(&window, clip, "shadows"), [0.0; 3], "одна отмена");

    // С Shift та же мышь двигает точку заметно меньше.
    drag(&mut window, start, &path, Modifiers::SHIFT);
    let [fine, ..] = wheel(&window, clip, "shadows");
    assert!(fine > 0.02 && fine < blue * 0.4, "{fine} против {blue}");

    // За краем круга цвет остаётся на краю.
    let far = [start + vec2(200.0, 0.0), start + vec2(400.0, 0.0)];
    drag(&mut window, start, &far, Modifiers::NONE);
    let [blue, red, _] = wheel(&window, clip, "shadows");
    assert!((blue.hypot(red) - 1.0).abs() < 1e-3, "{blue} {red}");
    // Кнопка сброса не сдвинула круг.
    assert_eq!(editor(&mut window, "Shadows color"), disc);
    window.click("Reset Shadows");
    assert_eq!(wheel(&window, clip, "shadows"), [0.0; 3]);
}

#[test]
fn brightness_has_its_own_slider_and_scope() {
    let (mut window, clip) = corrected(TALL);
    let slider = |window: &Window| {
        let role = Role::Slider;
        let node = window
            .harness
            .get_by_role_and_label(role, "Highlights brightness");
        node.rect()
    };
    let _ = editor(&mut window, "Highlights color");
    let place = slider(&window);
    let up = place.center() - vec2(0.0, place.height() / 4.0);
    drag(&mut window, place.center(), &[up], Modifiers::NONE);
    let [blue, red, stops] = wheel(&window, clip, "highlights");
    assert!(stops > 1.0 && (blue, red) == (0.0, 0.0), "{stops}");

    for (label, scope) in [
        ("Highlights color", ScopeKind::Vectorscope),
        ("Zones", ScopeKind::Waveform),
    ] {
        let at = editor(&mut window, label).center();
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PRIMARY,
            pressed,
            modifiers: Modifiers::NONE,
        };
        window.harness.event(Event::PointerMoved(at));
        window.harness.event(button(true));
        window.settle();
        assert_eq!(window.app().state.scopes.adjusting, Some(scope), "{label}");
        window.harness.event(button(false));
        window.settle();
    }
}

#[test]
fn a_zone_border_pushes_the_other_one() {
    let (mut window, clip) = corrected(TALL);
    let strip = editor(&mut window, "Zones");
    // Границы стоят на −2 и +1 при размахе от −6 до 4.
    let at = |share: f32| strip.lerp_inside(vec2(share, 0.5));
    drag(&mut window, at(0.4), &[at(0.6), at(0.9)], Modifiers::NONE);
    let KnobValue::Vector2([shadows, highlights]) = value(&window, clip, "borders") else {
        panic!("границы — два числа");
    };
    assert!((shadows - 3.0).abs() < 0.15, "{shadows}");
    assert_eq!(shadows, highlights);
}

#[test]
fn a_low_window_shows_one_wheel_and_a_choice_of_zones() {
    let (mut window, clip) = corrected(LOW);
    let _ = editor(&mut window, "Global color");
    let shown = |window: &Window, label: &str| {
        let mut found = window.harness.query_all_by_label(label);
        found.next().is_some()
    };
    assert!(!shown(&window, "Shadows color"));
    window.click("Shadows");
    assert!(shown(&window, "Shadows color") && !shown(&window, "Global color"));
    let start = editor(&mut window, "Shadows color").center();
    drag(
        &mut window,
        start,
        &[start - vec2(0.0, 20.0)],
        Modifiers::NONE,
    );
    assert!(wheel(&window, clip, "shadows")[1] > 0.2);
}

#[test]
fn a_wheel_is_animated_like_any_other_knob() {
    let (mut window, clip) = corrected(TALL);
    let _ = editor(&mut window, "Global color");
    window.click("Add Color correction: Global keyframe at the playhead");
    window.seek(1.0);
    let start = editor(&mut window, "Global color").center();
    drag(
        &mut window,
        start,
        &[start + vec2(30.0, 0.0)],
        Modifiers::NONE,
    );
    let document = window.harness.state().document();
    let clip = document.clip(clip).unwrap();
    let effect = &clip.effects().instances()[0];
    let halfway = effect.value_at(
        knob("whole"),
        clip.local_time(super::editing_tests::seconds(0.5)),
    );
    let end = effect.value_at(
        knob("whole"),
        clip.local_time(super::editing_tests::seconds(1.0)),
    );
    let (Some(KnobValue::Vector3(halfway)), Some(KnobValue::Vector3(end))) = (halfway, end) else {
        panic!("круг — три числа");
    };
    assert!(
        end[0] > 0.3 && (halfway[0] - end[0] / 2.0).abs() < 0.02,
        "{halfway:?} {end:?}"
    );
}
