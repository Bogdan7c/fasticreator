//! Путь клипа и точка вращения руками: мышью на кадре, строками инспектора и меню.
use super::compound_tests::double_click;
use super::editing_tests::{PRIMARY, Window, seconds};
use super::mask_tests::drag;
use super::sound_tests::undo;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::{
    clip_style::ClipStyle,
    ids::ClipId,
    keyframe::{Bend, KeyframeParameter, MotionPath, Whisker},
    mask::MaskVector,
    project::Clip,
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;

fn v(x: f32, y: f32) -> MaskVector {
    MaskVector::new(x, y)
}

fn clip_of(window: &Window, clip: ClipId) -> &Clip {
    window.harness.state().document().clip(clip).unwrap()
}

pub(super) fn path(window: &Window, clip: ClipId) -> &MotionPath {
    clip_of(window, clip).keyframes().path()
}

fn places(window: &Window, clip: ClipId) -> Vec<MaskVector> {
    let keys = path(window, clip).track().keys().iter();
    keys.map(|key| key.value.place()).collect()
}

fn look(window: &Window, clip: ClipId, at: f64) -> ClipStyle {
    clip_of(window, clip).evaluated_style_at(seconds(at))
}

fn center(window: &Window, label: &str) -> Pos2 {
    window.harness.get_by_label(label).rect().center()
}

fn is_there(window: &Window, label: &str) -> bool {
    window.harness.query_all_by_label(label).next().is_some()
}

fn near(left: MaskVector, right: MaskVector) -> bool {
    left.minus(right).length() < 1.0
}

/// Окно, в котором клип уменьшен и трижды поставлен рукой в разные места.
fn travelled() -> (Window, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1700.0, 1100.0));
    window.settle();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    let mut style = clip_of(&window, clip).style().clone();
    style.set_scale_axes(40.0, 40.0);
    let edit = EditorCommand::SetClipStyle { clip, style };
    let edit = EditorAction::Command(edit);
    window.app().apply_actions(vec![edit]);
    window.settle();
    window.click("Add Position keyframe at the playhead");
    for (at, by) in [
        (2.0, Vec2::new(120.0, -80.0)),
        (4.0, Vec2::new(120.0, 80.0)),
    ] {
        window.seek(at);
        let middle = body(&window, clip, at);
        // Мимо точки пути, но всё ещё за сам клип.
        drag(&mut window, middle + Vec2::new(30.0, 30.0), by);
    }
    (window, clip)
}

/// Середина клипа на экране: рамка кадра известна по имени.
fn body(window: &Window, clip: ClipId, at: f64) -> Pos2 {
    let stage = window.harness.get_by_label("Project frame").rect();
    let frame = window.harness.state().document().settings().frame_size();
    let share = (stage.width() / frame.width() as f32).min(stage.height() / frame.height() as f32);
    let middle = look(window, clip, at).middle();
    stage.center() + Vec2::new(middle.x, middle.y) * share
}

#[test]
fn dragging_the_clip_at_new_moments_draws_a_path() {
    let (window, clip) = travelled();
    let points = places(&window, clip);
    assert_eq!(points.len(), 3);
    assert!(points[1].x > 50.0 && points[1].y < -30.0, "{points:?}");
    assert!(
        points[2].x > points[1].x && points[2].y.abs() < 2.0,
        "{points:?}"
    );
    // Середина дуги выше прямой между точками: путь плавный сам по себе.
    let halfway = look(&window, clip, 1.0);
    let straight = v(points[1].x / 2.0, points[1].y / 2.0);
    assert!(halfway.pos_y < straight.y - 3.0, "{halfway:?}");
    for number in 1..=3 {
        let at = f64::from(number - 1) * 2.0;
        assert!(is_there(
            &window,
            &format!("Path point {number} at {at:.2} s")
        ));
    }
    assert!(
        !is_there(&window, "Path handle after the point"),
        "усы ждут выбора точки"
    );
}

#[test]
fn a_point_moves_under_the_hand_without_moving_the_playhead() {
    let (mut window, clip) = travelled();
    let before = places(&window, clip);
    let point = center(&window, "Path point 2 at 2.00 s");
    drag(&mut window, point, Vec2::new(0.0, -40.0));
    let after = places(&window, clip);
    assert!(after[1].y < before[1].y - 20.0 && (after[1].x - before[1].x).abs() < 1.0);
    assert_eq!((after[0], after[2]), (before[0], before[2]));
    assert_eq!(window.app().state.player.playhead(), seconds(4.0));
    undo(&mut window);
    assert_eq!(
        places(&window, clip),
        before,
        "весь жест — одна запись истории"
    );
}

/// Точку пути выбирают и на кадре, когда ряды ключей свёрнуты: Delete стирает её, а не клип.
#[test]
fn delete_takes_the_point_chosen_on_the_picture() {
    let (mut window, clip) = travelled();
    assert!(!window.app().state.timeline.keys.is_open());
    let point = center(&window, "Path point 2 at 2.00 s");
    window.click_at(point, PRIMARY, Modifiers::NONE);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(places(&window, clip).len(), 2);
    let middle = body(&window, clip, 4.0) + Vec2::new(30.0, 30.0);
    window.click_at(middle, PRIMARY, Modifiers::NONE);
    window.press(Modifiers::NONE, Key::Delete);
    assert!(window.app().document().clip(clip).is_none());
}

#[test]
fn whiskers_bend_the_line_and_part_with_alt() {
    let (mut window, clip) = travelled();
    let point = center(&window, "Path point 2 at 2.00 s");
    window.click_at(point, PRIMARY, Modifiers::NONE);
    let whiskers = |window: &Window| {
        let point = path(window, clip)
            .track()
            .key_at(seconds(2.0))
            .unwrap()
            .value;
        Whisker::BOTH.map(|side| point.whisker(side))
    };
    let before = whiskers(&window);
    let handle = center(&window, "Path handle after the point");
    drag(&mut window, handle, Vec2::new(0.0, 60.0));
    let [arriving, leaving] = whiskers(&window);
    assert!(leaving.y > before[1].y + 30.0);
    let turn = arriving.dot(leaving) / (arriving.length() * leaving.length());
    assert!(turn < -0.999, "второй ус остался на той же прямой: {turn}");
    // Место точки и форма остальных кусков прежние.
    let point = path(&window, clip)
        .track()
        .key_at(seconds(2.0))
        .unwrap()
        .value;
    assert_eq!(point.bend(), Bend::Free);

    let handle = center(&window, "Path handle after the point");
    drag_with(&mut window, handle, Vec2::new(40.0, -50.0), Modifiers::ALT);
    assert!(
        near(whiskers(&window)[0], arriving),
        "с Alt второй ус стоит"
    );
    assert!(!near(whiskers(&window)[1], leaving));
}

/// Жест мышью с зажатой клавишей.
fn drag_with(window: &mut Window, from: Pos2, by: Vec2, modifiers: Modifiers) {
    window.harness.event(Event::ModifiersChanged(modifiers));
    window.harness.event(Event::PointerMoved(from));
    window.harness.step();
    button_with(window, from, true, modifiers);
    for share in [0.4, 1.0] {
        window.harness.event(Event::PointerMoved(from + by * share));
        window.harness.step();
    }
    button_with(window, from + by, false, modifiers);
    window
        .harness
        .event(Event::ModifiersChanged(Modifiers::NONE));
    window.settle();
}

fn button_with(window: &mut Window, pos: Pos2, pressed: bool, modifiers: Modifiers) {
    window.harness.event(Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers,
    });
    window.harness.step();
}

/// Точка экрана, где клип проходит в момент `at`: по двум точкам пути известен масштаб кадра.
fn on_line(window: &Window, clip: ClipId, at: f64) -> Pos2 {
    let (first, last) = (
        center(window, "Path point 1 at 0.00 s"),
        center(window, "Path point 3 at 4.00 s"),
    );
    let points = places(window, clip);
    let share = (last.x - first.x) / (points[2].x - points[0].x);
    let style = look(window, clip, at);
    first + Vec2::new(style.pos_x - points[0].x, style.pos_y - points[0].y) * share
}

#[test]
fn the_line_carries_the_whole_path() {
    let (mut window, clip) = travelled();
    let before = places(&window, clip);
    let grip = on_line(&window, clip, 0.8);
    drag_with(&mut window, grip, Vec2::new(30.0, 50.0), Modifiers::SHIFT);
    let after = places(&window, clip);
    let by = after[0].minus(before[0]);
    assert!(by.x > 15.0 && by.y > 25.0, "{by:?}");
    for (after, before) in after.iter().zip(&before) {
        assert!(near(after.minus(*before), by));
    }
}

/// Линия и точка всегда проходят через сам клип, но без клавиш рука двигает клип, а не путь.
#[test]
fn a_plain_drag_moves_the_clip_and_never_the_path() {
    let (mut window, clip) = travelled();
    let before = places(&window, clip);
    window.seek(1.0);
    let grip = on_line(&window, clip, 1.0);
    drag(&mut window, grip, Vec2::new(0.0, 70.0));
    let after = places(&window, clip);
    assert_eq!(after.len(), 4, "новая точка под плеером: {after:?}");
    assert_eq!([after[0], after[2], after[3]], before[..]);

    // После последней точки клип стоит на ней. Рука ставит новую, а старая не двигается.
    window.seek(6.0);
    let last = center(&window, "Path point 4 at 4.00 s");
    drag(&mut window, last, Vec2::new(-80.0, -60.0));
    let later = places(&window, clip);
    assert_eq!(later.len(), 5, "{later:?}");
    assert_eq!(later[..4], after[..]);
}

/// Точку проносят над самим клипом: начатый жест он не перехватывает.
#[test]
fn a_held_point_passes_over_the_clip() {
    let (mut window, clip) = travelled();
    let before = places(&window, clip);
    let first = center(&window, "Path point 1 at 0.00 s");
    let last = center(&window, "Path point 3 at 4.00 s");
    let by = last - first + Vec2::new(0.0, 60.0);
    window.harness.event(Event::PointerMoved(first));
    window.harness.step();
    button_with(&mut window, first, true, Modifiers::NONE);
    for at in [first + Vec2::new(40.0, 0.0), last, last, first + by] {
        window.harness.event(Event::PointerMoved(at));
        window.harness.step();
    }
    button_with(&mut window, first + by, false, Modifiers::NONE);
    window.settle();
    let after = places(&window, clip);
    assert!(after[0].y > before[2].y + 40.0, "{after:?}");
    assert_eq!(after[1..], before[1..]);
    assert_eq!(window.app().state.canvas.path_grip(), None);
    undo(&mut window);
    assert_eq!(places(&window, clip), before);
}

#[test]
fn a_double_click_adds_a_point_and_changes_nothing() {
    let (mut window, clip) = travelled();
    let moments: Vec<f64> = (0..=40).map(|step| f64::from(step) / 10.0).collect();
    let course = |window: &Window| -> Vec<MaskVector> {
        let looks = moments.iter().map(|at| look(window, clip, *at));
        looks.map(|style| v(style.pos_x, style.pos_y)).collect()
    };
    let before = course(&window);
    let at = on_line(&window, clip, 1.2);
    double_click(&mut window, at);
    assert_eq!(places(&window, clip).len(), 4);
    for (after, before) in course(&window).into_iter().zip(before) {
        assert!(near(after, before), "{after:?} {before:?}");
    }
}

/// У титра двойной щелчок печатает: по буквам — всегда, а по линии пути ставит на ней точку.
#[test]
fn the_path_of_a_title_takes_its_own_double_click() {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1700.0, 1100.0));
    window.app().create_title();
    window.settle();
    let clip = window.app().state.selection().clips()[0];
    for (at, place) in [
        (0.0, v(-600.0, 0.0)),
        (1.0, v(0.0, -300.0)),
        (2.0, v(600.0, 0.0)),
    ] {
        let edit = EditorCommand::SetClipPathPoint {
            clip,
            at: seconds(at),
            place,
            bend: Bend::Smooth,
        };
        window
            .app()
            .apply_actions(vec![EditorAction::Command(edit)]);
    }
    window.seek(0.0);
    let (first, last) = (
        center(&window, "Path point 1 at 0.00 s"),
        center(&window, "Path point 3 at 2.00 s"),
    );
    let share = (last.x - first.x) / 1200.0;
    let style = look(&window, clip, 1.4);
    let line = first + Vec2::new(style.pos_x + 600.0, style.pos_y) * share;
    double_click(&mut window, line);
    assert!(
        !window.app().state.title_tool.writing().is_some(),
        "щелчок достался линии"
    );
    assert_eq!(places(&window, clip).len(), 4);

    // Пауза, чтобы новая пара щелчков не стала продолжением прежней.
    window.harness.run_steps(20);
    double_click(&mut window, first);
    assert!(
        window.app().state.title_tool.writing().is_some(),
        "по буквам печатают"
    );
    assert_eq!(places(&window, clip).len(), 4);
}

#[test]
fn the_menu_of_a_point_makes_a_corner_and_an_even_speed() {
    let (mut window, clip) = travelled();
    let point = center(&window, "Path point 2 at 2.00 s");
    window.click_at(point, PointerButton::Secondary, Modifiers::NONE);
    window.click("Corner");
    let middle = |window: &Window| path(window, clip).track().keys()[1];
    assert_eq!(middle(&window).value.bend(), Bend::Corner);
    let point = center(&window, "Path point 2 at 2.00 s");
    drag(&mut window, point, Vec2::new(-90.0, 0.0));
    window.click_at(
        center(&window, "Path point 2 at 2.00 s"),
        PointerButton::Secondary,
        Modifiers::NONE,
    );
    window.click("Same speed all the way");
    assert!(
        middle(&window).at < seconds(1.9),
        "короткий кусок проходится быстрее"
    );
}

/// Разведённые оси возвращают две строки с ползунками, а собранные — путь.
#[test]
fn axes_are_separated_and_joined_from_the_menu() {
    let (mut window, clip) = travelled();
    let halfway = look(&window, clip, 1.0);
    let point = center(&window, "Path point 2 at 2.00 s");
    window.click_at(point, PointerButton::Secondary, Modifiers::NONE);
    window.click("Separate X and Y");
    assert!(!path(&window, clip).is_animated());
    assert!(is_there(
        &window,
        "Remove Position X keyframe at the playhead"
    ));
    assert!(!is_there(&window, "Path point 1 at 0.00 s"));
    let apart = look(&window, clip, 1.0);
    assert!(near(
        v(apart.pos_x, apart.pos_y),
        v(halfway.pos_x, halfway.pos_y)
    ));
    let diamond = center(&window, "Remove Position X keyframe at the playhead");
    window.click_at(diamond, PointerButton::Secondary, Modifiers::NONE);
    window.click("Join X and Y");
    assert!(path(&window, clip).is_animated());
}

/// Точку выбирают одним щелчком, и клип от этого не двигается; дальше он растёт от неё.
#[test]
fn a_ready_pivot_keeps_the_picture_and_leads_the_growth() {
    let (mut window, clip) = travelled();
    let before = look(&window, clip, 4.0).middle();
    window.harness.get_by_value("Center").click();
    window.settle();
    window.click("Pivot: Bottom");
    let style = look(&window, clip, 4.0);
    assert!(
        style.pivot.y > 100.0 && style.pivot.x.abs() < 0.01,
        "{:?}",
        style.pivot
    );
    assert!(near(style.middle(), before));
    assert!(
        is_there(&window, "Pivot on the picture"),
        "точка не в середине видна на кадре"
    );
    let foot = style.on_frame(style.pivot);

    // Угол рамки тянут — нижний край стоит.
    let share = {
        let stage = window.harness.get_by_label("Project frame").rect();
        let frame = window.harness.state().document().settings().frame_size();
        (stage.width() / frame.width() as f32).min(stage.height() / frame.height() as f32)
    };
    let half = window
        .harness
        .state()
        .document()
        .settings()
        .frame_size()
        .width() as f32
        / 2.0;
    let half_height = window
        .harness
        .state()
        .document()
        .settings()
        .frame_size()
        .height() as f32
        / 2.0;
    let corner = style.on_frame(v(-half, -half_height));
    let stage = window.harness.get_by_label("Project frame").rect().center();
    let corner = stage + Vec2::new(corner.x, corner.y) * share;
    drag(&mut window, corner, Vec2::new(-60.0, -60.0));
    let grown = look(&window, clip, 4.0);
    assert!(
        grown.scale_x() > style.scale_x() + 5.0,
        "{}",
        grown.scale_x()
    );
    assert!(near(grown.on_frame(grown.pivot), foot));
}

#[test]
fn the_pivot_is_dragged_on_the_picture_when_asked() {
    let (mut window, clip) = travelled();
    assert!(
        !is_there(&window, "Pivot on the picture"),
        "в середине отметка не нужна"
    );
    window.harness.get_by_value("Center").click();
    window.settle();
    window.click("Move it on the picture");
    let before = look(&window, clip, 4.0).middle();
    let mark = center(&window, "Pivot on the picture");
    drag(&mut window, mark, Vec2::new(47.0, 33.0));
    let style = look(&window, clip, 4.0);
    assert!(
        style.pivot.x > 40.0 && style.pivot.y > 25.0,
        "{:?}",
        style.pivot
    );
    assert!(near(style.middle(), before));
    assert_eq!(
        places(&window, clip).len(),
        3,
        "новых точек пути не появилось"
    );
}

/// Настройка «путь идёт плавно» решает, как проходится новая точка.
#[test]
fn the_setting_chooses_how_new_points_are_passed() {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    window
        .app()
        .change_settings(|own| own.round_paths = !own.round_paths);
    window.click("Add Position keyframe at the playhead");
    let bend = |window: &Window| path(window, clip).track().keys()[0].value.bend();
    assert_eq!(bend(&window), Bend::Corner);
    let parameter = KeyframeParameter::Position;
    assert!(clip_of(&window, clip).keyframe_track(parameter).is_some());
}

/// Точка, которую поставили двойным щелчком по линии, выбрана: Delete убирает её, а не клип.
#[test]
fn delete_takes_the_point_just_placed_on_the_line() {
    let (mut window, clip) = travelled();
    let before = places(&window, clip);
    let at = on_line(&window, clip, 1.2);
    double_click(&mut window, at);
    assert_eq!(places(&window, clip).len(), 4);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(places(&window, clip), before);
}
