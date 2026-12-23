//! Рука на кадре в живом окне: цвет узнаёт видеокарта, а двигаются настоящие ручки.
use super::super::{
    editing_tests::Window,
    frame_looks::LookPurpose,
    random_edits_tests::drag,
    scope_desk::tests::{painted, show_pictures, window as window_on_gpu},
    shape_knob_tests::value,
};
use crate::{model::ids::ClipId, workspace::scopes::ScopeKind};
use effect_catalog::KnobValue;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable as _;
use std::time::{Duration, Instant};

const TAKE: &str = "Edit on the picture: drag a color";
const FINISH: &str = "Finish editing on the picture";
const DARK: [u8; 3] = [40; 3];
const LIGHT: [u8; 3] = [240; 3];
const BRICK: [u8; 3] = [190, 80, 60];
const TEAL: [u8; 3] = [50, 150, 160];
/// Первые точки пути рука не считает.
const SLACK: f32 = 8.0;

/// Клип с предложенной коррекцией, открытая вкладка инструмента и рука на кадре. Сам кадр серый:
/// цвет рука обязана узнать на входе инструмента.
fn hand_on(page: &str, colours: [[u8; 3]; 2]) -> (Window, ClipId) {
    let mut window = window_on_gpu();
    window.harness.set_size(vec2(1600.0, 1000.0));
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    window.open_inspector_tab("Color");
    window.click(page);
    window.click(TAKE);
    let state = window.app().fake_playback().state();
    let views: Vec<_> = state.views.iter().map(|view| view.tag).collect();
    drop(state);
    assert_eq!(views, [LookPurpose::ToolInput.tag()]);
    see(&mut window, colours);
    (window, clip)
}

fn see(window: &mut Window, colours: [[u8; 3]; 2]) {
    let gray = painted([[128; 3]; 2]);
    let views = vec![(LookPurpose::ToolInput, painted(colours))];
    show_pictures(window, gray, views);
}

/// Точка на левой или правой половине кадра.
fn spot(window: &Window, side: f32) -> Pos2 {
    let label = "Color on the picture";
    let stage = window.harness.get_by_label(label).rect();
    stage.center() + vec2(100.0 * side, 0.0)
}

/// Наводит указатель и ждёт, пока видеокарта назовёт цвет под ним.
fn point(window: &mut Window, at: Pos2) {
    window.harness.event(Event::PointerMoved(at));
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        window.harness.step();
        let hand = &window.harness.state().state.color_hand;
        let asked = hand.eye.asked().expect("указатель на кадре");
        if hand.eye.picked().is_some_and(|picked| picked.at == asked) {
            return;
        }
        assert!(Instant::now() < deadline, "цвет не пришёл");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Ведёт цвет на `side` половине кадра вверх на `up` и вправо на `right` точек.
fn pull(window: &mut Window, side: f32, [up, right]: [f32; 2], modifiers: Modifiers) {
    let from = spot(window, side);
    point(window, from);
    let past = |way: f32| way + SLACK * if way == 0.0 { 0.0 } else { way.signum() };
    drag(
        window,
        from,
        &[from + vec2(past(right), -past(up))],
        modifiers,
    );
    window.settle();
}

fn effects(window: &Window, clip: ClipId) -> usize {
    let document = window.harness.state().controller.document();
    document.clip(clip).unwrap().effects().instances().len()
}

fn number(window: &Window, clip: ClipId, name: &str) -> f32 {
    value(window, clip, name).number().unwrap()
}

fn stops(window: &Window, clip: ClipId, name: &str) -> f32 {
    let KnobValue::Vector3([_, _, stops]) = value(window, clip, name) else {
        panic!("{name} — круг");
    };
    stops
}

#[test]
fn the_hand_moves_the_wheel_of_the_tone_it_holds() {
    let (mut window, clip) = hand_on("Wheels", [DARK, LIGHT]);
    assert_eq!(
        effects(&window, clip),
        0,
        "сама по себе рука ничего не меняет"
    );
    pull(&mut window, -1.0, [60.0, 24.0], Modifiers::NONE);
    assert!((stops(&window, clip, "shadows") - 0.5).abs() < 1e-3);
    assert!((number(&window, clip, "saturation") - 10.0).abs() < 0.1);
    assert_eq!(stops(&window, clip, "highlights"), 0.0);
    see(&mut window, [DARK, LIGHT]);
    pull(&mut window, 1.0, [-120.0, 0.0], Modifiers::NONE);
    assert!((stops(&window, clip, "highlights") + 1.0).abs() < 1e-3);
    assert!((stops(&window, clip, "shadows") - 0.5).abs() < 1e-3);
    // Каждая протяжка — один шаг истории; первая ещё и положила правку на клип.
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(stops(&window, clip, "highlights"), 0.0);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(effects(&window, clip), 0);
}

#[test]
fn a_hue_is_led_on_the_picture_and_shift_turns_it() {
    let (mut window, clip) = hand_on("Hue", [BRICK, TEAL]);
    let height = |window: &Window, name: &str| {
        let KnobValue::Curve(curve) = value(window, clip, name) else {
            panic!("{name} — кривая");
        };
        let place = |[red, green, blue]: [u8; 3]| {
            let signal = [red, green, blue].map(|part| f64::from(part) / 255.0);
            curve.value_at(color::hue_place(signal).unwrap() as f32)
        };
        [BRICK, TEAL].map(place)
    };
    pull(&mut window, 1.0, [0.0, 120.0], Modifiers::NONE);
    let [brick, teal] = height(&window, "hue-saturation");
    assert!((teal - 0.5).abs() < 0.02 && brick == 0.0, "{brick} {teal}");
    assert_eq!(height(&window, "hue-brightness"), [0.0; 2]);
    see(&mut window, [BRICK, TEAL]);
    pull(&mut window, 1.0, [0.0, 60.0], Modifiers::SHIFT);
    let [brick, teal] = height(&window, "hue-turn");
    assert!((teal - 0.25).abs() < 0.02 && brick == 0.0, "{brick} {teal}");
    assert!((height(&window, "hue-saturation")[1] - 0.5).abs() < 0.02);
    assert_eq!(
        window.app().state.scopes.adjusting,
        None,
        "прибор виден, только пока ведут"
    );
}

#[test]
fn the_hand_opens_the_range_of_its_colour() {
    let (mut window, clip) = hand_on("Ranges", [BRICK, TEAL]);
    assert!(window.harness.query_by_label("Reset Cyan").is_none());
    pull(&mut window, 1.0, [48.0, -120.0], Modifiers::NONE);
    let KnobValue::Vector4([_, hue, saturation, brightness]) = value(&window, clip, "range-cyan")
    else {
        panic!("диапазон");
    };
    assert_eq!(hue, 0.0);
    assert!((saturation + 0.5).abs() < 0.01 && (brightness - 0.2).abs() < 0.01);
    // Ползунки этого диапазона видны в панели.
    assert!(window.harness.query_by_label("Reset Cyan").is_some());
}

#[test]
fn a_gray_place_has_no_hue_to_lead() {
    let (mut window, clip) = hand_on("Warper", [DARK, BRICK]);
    pull(&mut window, -1.0, [90.0, 90.0], Modifiers::NONE);
    assert_eq!(effects(&window, clip), 0);
    pull(&mut window, 1.0, [-75.0, 0.0], Modifiers::NONE);
    let KnobValue::Grid(grid) = value(&window, clip, "warper") else {
        panic!("сетка");
    };
    let moved: Vec<_> = grid.shifts().iter().filter(|it| **it != [0.0; 2]).collect();
    assert_eq!(moved.len(), 1);
    assert!(
        (moved[0][1] + 0.5).abs() < 1e-3 && moved[0][0] == 0.0,
        "{moved:?}"
    );
}

#[test]
fn escape_returns_the_picture_and_then_puts_the_hand_away() {
    let (mut window, clip) = hand_on("Curves", [DARK, LIGHT]);
    let from = spot(&window, -1.0);
    point(&mut window, from);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(button(from, true));
    window.harness.step();
    let to = from - vec2(0.0, 60.0);
    window.harness.event(Event::PointerMoved(to));
    window.harness.step();
    window.harness.step();
    assert_eq!(effects(&window, clip), 1);
    let scope = window.app().state.scopes.adjusting;
    assert_eq!(scope, Some(ScopeKind::Waveform));
    window.press(Modifiers::NONE, Key::Escape);
    window.harness.event(button(to, false));
    window.settle();
    assert_eq!(effects(&window, clip), 0);
    assert!(window.app().state.color_hand.is_out(), "рука ещё на кадре");
    window.press(Modifiers::NONE, Key::Escape);
    window.settle();
    assert!(!window.app().state.color_hand.is_out());
    let state = window.app().fake_playback().state();
    assert!(state.views.is_empty(), "лишний вид больше не рисуют");
}

#[test]
fn the_hand_leaves_with_its_panel() {
    let (mut window, _) = hand_on("Wheels", [DARK, LIGHT]);
    window.open_inspector_tab("Video");
    assert!(!window.app().state.color_hand.is_out());
    window.open_inspector_tab("Color");
    window.click(TAKE);
    let buttons = window
        .harness
        .get_all_by_role_and_label(Role::Button, FINISH);
    // Одна кнопка в панели, вторая над кадром.
    assert_eq!(buttons.count(), 2);
    window.app().state.clear_selection();
    window.settle();
    assert!(!window.app().state.color_hand.is_out());
}
