//! Смаз движения в живом окне: строка приходит вместе с движением, а выбор доходит до движка.
use super::{creative_tests::cut_video_app, editing_tests::Window, motion_tests::add};
use crate::{
    editor::{DocumentOrigin, EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        motion::MotionPlace,
        motion_blur::{ClipBlur, ShutterAngle},
    },
};
use egui::{Event, Key, Modifiers, MouseWheelUnit, TouchPhase, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;

const RESET: &str = "Reset Motion blur";

fn window() -> (Window, ClipId) {
    let mut window = Window::new();
    let (app, clips) = cut_video_app();
    let document = app.document().clone();
    window.app().replace_document(document, DocumentOrigin::New);
    window.app().state.select_clip(clips[0]);
    window.settle();
    (window, clips[0])
}

/// Какую часть кадра открыт затвор первого клипа у движка.
fn shutter(window: &mut Window) -> Option<f64> {
    let timeline = window.app().fake_playback().state().timeline.clone();
    let clip = &timeline.visual_tracks[0].clips[0];
    clip.shutter.map(|shutter| shutter.share)
}

fn blur(window: &mut Window, clip: ClipId) -> ClipBlur {
    window.app().document().clip(clip).unwrap().blur()
}

/// Открывает список, на котором сейчас написано `shown`, и выбирает в нём строку.
fn choose(window: &mut Window, shown: &str, row: &str) {
    let find = |window: &Window, act: fn(&egui_kittest::Node<'_>)| {
        let mut lists = window.harness.get_all_by_role(Role::ComboBox);
        let list = lists.find(|list| list.value().as_deref() == Some(shown));
        act(&list.expect("список смаза"));
    };
    find(window, |list| list.scroll_to_me());
    window.settle();
    find(window, |list| list.click());
    window.settle();
    window
        .harness
        .get_by_role_and_label(Role::Button, row)
        .click();
    window.settle();
}

#[test]
fn the_row_comes_with_motion_and_the_choice_reaches_the_engine() {
    const USUAL: &str = "As in project (180°)";
    let (mut window, clip) = window();
    let is_shown = |window: &Window| window.harness.query_by_label("Motion blur").is_some();
    assert!(!is_shown(&window), "стоящему клипу смаз ни к чему");
    assert_eq!(shutter(&mut window), None);
    add(&mut window, MotionPlace::In, "Slide");
    assert!(is_shown(&window));
    assert_eq!(shutter(&mut window), Some(0.5));

    choose(&mut window, USUAL, "Off");
    assert_eq!(blur(&mut window, clip), ClipBlur::Off);
    assert_eq!(shutter(&mut window), None);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(shutter(&mut window), Some(0.5));

    // Свой затвор начинается с того же угла, и под списком появляется его ручка.
    assert!(window.harness.query_by_label("Shutter").is_none());
    choose(&mut window, USUAL, "Own shutter");
    let own = ClipBlur::Own(ShutterAngle::HALF_TURN);
    assert_eq!(blur(&mut window, clip), own);
    assert!(
        window
            .harness
            .query_all_by_label("Shutter")
            .next()
            .is_some()
    );
    window.click(RESET);
    assert_eq!(blur(&mut window, clip), ClipBlur::ByProject);
}

/// Движение убрали, а выбор остался: строка на месте, иначе его было бы не снять.
#[test]
fn a_choice_stays_visible_without_motion() {
    let (mut window, clip) = window();
    let off = EditorCommand::SetClipsBlur {
        clips: vec![clip],
        blur: ClipBlur::Off,
    };
    window.app().apply_actions(vec![EditorAction::Command(off)]);
    window.settle();
    window.click(RESET);
    assert_eq!(blur(&mut window, clip), ClipBlur::ByProject);
    assert!(window.harness.query_by_label("Motion blur").is_none());
}

#[test]
fn the_project_setting_is_in_the_export_window() {
    let (mut window, _) = window();
    add(&mut window, MotionPlace::In, "Slide");
    let change = |window: &mut Window, change: &dyn Fn(&mut Window)| {
        let format = window.app().document().settings().label();
        window.click(&format);
        change(window);
        window.click("Apply");
    };
    let flip = |window: &mut Window| {
        let switch = window
            .harness
            .get_by_role_and_label(Role::CheckBox, "Motion blur");
        switch.click();
        window.settle();
    };
    change(&mut window, &flip);
    assert_eq!(shutter(&mut window), None);
    assert!(!window.app().document().settings().motion_blur().enabled);
    change(&mut window, &flip);
    assert_eq!(shutter(&mut window), Some(0.5));

    for (typed, share) in [("90", 0.25), ("90000", 2.0)] {
        let known = window.app().document().settings().motion_blur().angle;
        let known = known.degrees().to_string();
        let retype = |window: &mut Window| {
            let field = |node: &egui_kittest::Node<'_>| node.value().as_deref() == Some(&known);
            let fields = window.harness.get_all_by_role(Role::TextInput);
            let field = fields.into_iter().find(field).expect("угол затвора");
            field.click();
            window.settle();
            window.press(Modifiers::CTRL | Modifiers::COMMAND, Key::A);
            window.harness.event(egui::Event::Text(typed.to_owned()));
            window.settle();
        };
        change(&mut window, &retype);
        assert_eq!(shutter(&mut window), Some(share), "{typed}");
    }
    window.press(Modifiers::CTRL, Key::Z);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(shutter(&mut window), Some(0.5));
}

/// Движение вернули повтором, и в Transform встала строка Motion blur, а в тот же кадр человек крутил колесо. Раздел под курсором едет
/// ровно на столько, на сколько прокрутили.
#[test]
fn the_row_that_comes_does_not_eat_the_wheel() {
    for points in [0.0, 5.0, -5.0] {
        let (mut window, _) = window();
        add(&mut window, MotionPlace::In, "Slide");
        window.press(Modifiers::CTRL, Key::Z);
        let held = |window: &Window| window.harness.get_by_label("Masks").rect();
        window.harness.get_by_label("Masks").scroll_to_me();
        window.settle();
        // Крутить будет куда в обе стороны.
        for _ in 0..4 {
            window.harness.hover_at(held(&window).center());
            window.harness.event(wheel(-7.0));
            window.settle();
        }
        // Держится раздел, в котором человек нажимал сам: раскрыл и закрыл обратно.
        for _ in 0..2 {
            let place = held(&window).center();
            window.harness.drag_at(place);
            window.harness.drop_at(place);
            window.settle();
        }
        window.harness.hover_at(held(&window).center());
        window.settle();
        let stood = held(&window);
        assert!(window.harness.query_by_label("Motion blur").is_none());
        window.app().apply_actions(vec![EditorAction::Redo]);
        window.harness.event(wheel(points));
        window.harness.step();
        assert!(window.harness.query_by_label("Motion blur").is_some());
        let moved = held(&window).top() - stood.top();
        assert!((moved + points).abs() < 0.1, "{moved} вместо {}", -points);
    }
}

/// Поворот колеса: вниз — больше нуля. Меньше восьми точек egui отдаёт сразу, в одном кадре.
fn wheel(points: f32) -> Event {
    Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: Vec2::new(0.0, -points),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
    }
}
