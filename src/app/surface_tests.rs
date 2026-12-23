//! Титр на поверхности предмета в настоящем окне: включить, показать углы, потянуть, отменить.
use super::{
    super::editing_tests::{Window, seconds},
    tests::{FRAMES, NOTHING, answer, choose, drag, draw_box, objects, sightings, titled},
};
use crate::model::{
    ids::{ClipId, ObjectId},
    mask::MaskVector,
    tracking::{Corners, projected},
};
use egui::{Key, Modifiers, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;
use media_engine::tracking::{Sighting, TrackingProgress};
use projection::{Projection, Quad};

/// Предмет едет вправо и отворачивается: его правый край сжимается к середине.
fn turning_away(size: [f64; 2]) -> Vec<Sighting> {
    let turned = |(frame, sighting): (usize, Sighting)| {
        let [a, mut b, mut c, d] = Quad::upright(sighting.center, size).0;
        let squeeze = size[1] * 0.3 * frame as f64 / f64::from(FRAMES);
        b[1] += squeeze;
        c[1] -= squeeze;
        Sighting {
            surface: Quad([a, b, c, d]),
            ..sighting
        }
    };
    let found = sightings(FRAMES).into_iter();
    found.enumerate().map(turned).collect()
}

/// Титр, привязанный к предмету, который отворачивается от камеры.
fn attached() -> (Window, ClipId, ObjectId) {
    let (mut window, title) = titled();
    choose(&mut window, NOTHING, "Track an object…");
    draw_box(&mut window);
    window.settle();
    let size = {
        let state = window.app().fake_tracker.state();
        let mut orders = state.orders.values();
        orders.next().expect("рамка стала заказом").outline.size
    };
    let found = TrackingProgress {
        sightings: turning_away(size),
        share: 1.0,
        outcome: Some(Ok(())),
    };
    answer(&mut window, found);
    let object = objects(&window)[0].0;
    (window, title, object)
}

fn laid(window: &Window, title: ClipId, at: f64) -> Projection {
    let document = window.harness.state().document();
    let clip = document.clip(title).unwrap();
    clip.laid_at(seconds(at), &document.sights_of(title))
}

/// Середина титра до наклона, в пикселях проекта.
fn flat_middle(window: &Window, title: ClipId, at: f64) -> MaskVector {
    let document = window.harness.state().document();
    let clip = document.clip(title).unwrap();
    let look = clip.shown_style_at(seconds(at), &document.sights_of(title));
    MaskVector::new(look.pos_x, look.pos_y)
}

/// Она же на экране.
fn middle(window: &Window, title: ClipId, at: f64) -> MaskVector {
    projected(&laid(window, title, at), flat_middle(window, title, at)).unwrap()
}

fn surface(window: &Window, object: ObjectId) -> Option<Corners> {
    let objects = window.harness.state().document().tracked_objects();
    let object = objects.get(object).unwrap();
    object.surface().main().map(|key| key.corners)
}

fn is_tilted(projection: &Projection) -> bool {
    let [across, down, _] = projection.rows()[2];
    across.hypot(down) > 1e-6
}

/// Сколько пикселей проекта в точке окна: на столько уезжает плоский титр за рукой.
fn pixels_per_point(window: &mut Window, title: ClipId, at: f64) -> f32 {
    const PULL: f32 = 50.0;
    let frame = window.harness.get_by_label("Project frame").rect();
    let before = flat_middle(window, title, at).x;
    drag(
        window,
        frame.center() + Vec2::new(30.0, 20.0),
        Vec2::new(PULL, 0.0),
    );
    let pixels = (flat_middle(window, title, at).x - before) / PULL;
    window.press(Modifiers::CTRL, Key::Z);
    pixels
}

#[test]
fn a_title_is_laid_on_the_object_and_goes_where_the_hand_puts_it() {
    let (mut window, title, _) = attached();
    window.seek(6.0);
    let pixels = pixels_per_point(&mut window, title, 6.0);
    let before = middle(&window, title, 6.0);
    window.click("Follow surface");
    let follow = |window: &Window| {
        let document = window.harness.state().document();
        *document.clip(title).unwrap().follow().unwrap()
    };
    assert!(follow(&window).surface);
    assert!(middle(&window, title, 6.0).minus(before).length() < 0.5);
    assert!(
        !is_tilted(&laid(&window, title, 6.0)),
        "здесь ещё ничего не изменилось"
    );
    assert!(
        is_tilted(&laid(&window, title, 1.0)),
        "а там предмет повёрнут иначе"
    );
    // Остальные выключатели поверхность забрала себе.
    window.click("Follow size");
    assert!(!follow(&window).size);

    window.seek(1.0);
    let frame = window.harness.get_by_label("Project frame").rect();
    let (from, hand) = (Vec2::new(30.0, 20.0), Vec2::new(24.0, 40.0));
    let laid = laid(&window, title, 1.0);
    let in_project = |place: Vec2| MaskVector::new(place.x, place.y).times(pixels);
    // Точка титра, за которую взялись, в его плоских координатах.
    let taken = projected(&laid.back().unwrap(), in_project(from)).unwrap();
    let before = flat_middle(&window, title, 1.0);
    drag(&mut window, frame.center() + from, hand);
    let moved = flat_middle(&window, title, 1.0).minus(before);
    let now = projected(&laid, taken.plus(moved)).unwrap();
    let miss = now.minus(in_project(from + hand)).length();
    assert!(miss < 0.5, "точка осталась под рукой: {miss}");
    window.press(Modifiers::CTRL, Key::Z);
    window.press(Modifiers::CTRL, Key::Z);
    assert!(!follow(&window).surface);
}

#[test]
fn the_corners_of_the_surface_are_dragged_on_the_picture() {
    let (mut window, title, object) = attached();
    window.click("Follow surface");
    window.click("Fit to surface…");
    assert_eq!(window.app().state.track_tool.fitted_object(), Some(object));
    let stage = window.harness.get_by_label("Corners of the surface").rect();
    // Рамку рисовали 80×40 вокруг середины кадра: берём её правый верхний угол.
    let corner: Pos2 = stage.center() + Vec2::new(40.0, -20.0);
    drag(&mut window, corner, Vec2::new(-6.0, 12.0));
    let fitted = surface(&window, object).expect("углы записаны");
    let [a, b, c, d] = fitted.0;
    assert!(b.y > a.y + 1e-4, "угол опустили: {fitted:?}");
    assert!((c.y - d.y).abs() < 1e-4, "остальные на месте: {fitted:?}");
    assert!(is_tilted(&laid(&window, title, 0.0)), "титр лёг сразу");

    // Угол, протянутый через всю рамку, поверхности не ломает.
    drag(
        &mut window,
        corner + Vec2::new(-6.0, 12.0),
        Vec2::new(-100.0, 0.0),
    );
    let squeezed = surface(&window, object).unwrap();
    assert!(squeezed != fitted && squeezed.sound().is_some());
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(
        surface(&window, object),
        Some(fitted),
        "одно движение — одна отмена"
    );
    window.click("Reset corners");
    assert_eq!(surface(&window, object), None);
    assert!(!is_tilted(&laid(&window, title, 0.0)));
    window.click("Finish fitting corners");
    assert_eq!(window.app().state.track_tool.fitted_object(), None);
}

#[test]
fn corners_moved_on_another_frame_are_a_separate_fix() {
    let (mut window, _, object) = attached();
    window.click("Follow surface");
    window.click("Fit to surface…");
    let count = |window: &Window| {
        let objects = window.harness.state().document().tracked_objects();
        objects.get(object).unwrap().surface().keys().len()
    };
    let stage = window.harness.get_by_label("Corners of the surface").rect();
    let corner: Pos2 = stage.center() + Vec2::new(40.0, -20.0);
    drag(&mut window, corner, Vec2::new(-6.0, 12.0));
    let first = surface(&window, object);
    window.seek(2.0);
    drag(&mut window, stage.center(), Vec2::new(10.0, 0.0));
    assert_eq!(count(&window), 2);
    assert_eq!(surface(&window, object), first, "первые углы на месте");
    window.click("Remove the corners of this frame");
    assert_eq!((count(&window), surface(&window, object)), (1, first));
    window.click("Reset corners");
    assert_eq!(count(&window), 0);
}

#[test]
fn escape_and_another_selection_leave_the_corners() {
    let (mut window, _, object) = attached();
    window.click("Follow surface");
    window.click("Fit to surface…");
    window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(window.app().state.track_tool.fitted_object(), None);
    window.click("Fit to surface…");
    window.app().state.clear_selection();
    window.settle();
    assert_eq!(window.app().state.track_tool.fitted_object(), None);
    assert_eq!(surface(&window, object), None);
}
