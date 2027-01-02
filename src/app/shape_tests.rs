//! Фигуры глазами человека: рисование мышью, ручки в кадре, направляющие и инспектор.
mod rope;

use super::editing_tests::{PRIMARY, Window};
use super::effect_list_tests::double_click;
use super::mask_tests::drag;
use super::sound_tests::undo;
use super::tests::text_center;
use crate::library::LibraryTab;
use crate::model::{
    ids::ClipId,
    keyframe::KeyframeParameter,
    mask::{ContourPoint, MaskVector},
    project::{Clip, ClipSights, LaidArea, TrackKind},
    shape::{LineEnd, ShapeKind, ShapeKnob},
    time::Time,
};
use crate::state::last_choice::LastChoice;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use property::KnobValue;

fn open() -> Window {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1700.0, 1100.0));
    window.app().state.library.select_tab(LibraryTab::Graphics);
    window.settle();
    window
}

fn shapes(window: &Window) -> Vec<&Clip> {
    let clips = window.clips(TrackKind::Text).into_iter();
    clips.filter(|clip| clip.shape().is_some()).collect()
}

fn shape(window: &Window, clip: ClipId) -> &Clip {
    window.harness.state().document().clip(clip).unwrap()
}

/// Рамка фигуры в кадре, точки проекта.
fn area(clip: &Clip) -> LaidArea {
    let area = clip
        .shape_area(clip.start(), &ClipSights::default())
        .unwrap();
    LaidArea {
        center: clip.style().on_frame(area.center),
        size: area.size,
    }
}

/// Точка проекта на экране. Кадр вписан в просмотр по центру.
fn on_screen(window: &Window, x: f32, y: f32) -> Pos2 {
    let label = if window.harness.query_by_label("Draw a shape").is_some() {
        "Draw a shape"
    } else {
        "Project frame"
    };
    let stage = window.harness.get_by_label(label).rect();
    stage.center() + Vec2::new(x, y) * points(window)
}

/// Сколько точек экрана в одной точке проекта.
pub(in crate::app) fn points(window: &Window) -> f32 {
    let stage = ["Draw a shape", "Project frame"];
    let stage = stage
        .into_iter()
        .find_map(|label| window.harness.query_by_label(label));
    let stage = stage.unwrap().rect();
    let frame = window.harness.state().document().settings().frame_size();
    // Полоса кадра уже без строки транспорта, а расчёт ждёт её вместе с ней.
    let room = stage.size() + Vec2::new(0.0, crate::ui::preview::TRANSPORT_HEIGHT);
    let shown = crate::ui::preview::fit_frame(room, frame.aspect_ratio(), 100.0);
    shown.x / frame.width() as f32
}

/// Рисует фигуру от одной точки проекта до другой.
fn draw(window: &mut Window, kind: ShapeKind, from: (f32, f32), to: (f32, f32)) -> ClipId {
    window.click(&format!("Draw: {}", kind.label()));
    let start = on_screen(window, from.0, from.1);
    let by = Vec2::new(to.0 - from.0, to.1 - from.1) * points(window);
    drag(window, start, by);
    window.settle();
    window.harness.state().state.selection().primary().unwrap()
}

fn close(one: MaskVector, other: (f32, f32)) -> bool {
    one.minus(MaskVector::new(other.0, other.1)).length() < 3.0
}

fn center(window: &Window, label: &str) -> Pos2 {
    window.harness.get_by_label(label).rect().center()
}

/// Протяжка с зажатыми клавишами.
fn drag_with(window: &mut Window, from: Pos2, by: Vec2, modifiers: Modifiers) {
    window.harness.event(Event::ModifiersChanged(modifiers));
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers,
    };
    for event in [
        Event::PointerMoved(from),
        button(from, true),
        Event::PointerMoved(from + by / 2.0),
        Event::PointerMoved(from + by),
        button(from + by, false),
    ] {
        window.harness.event(event);
        window.harness.step();
    }
    window
        .harness
        .event(Event::ModifiersChanged(Modifiers::NONE));
    window.settle();
}

#[test]
fn a_drawn_shape_stands_where_the_mouse_went_and_is_one_step_of_history() {
    let mut window = open();
    let clip = draw(
        &mut window,
        ShapeKind::Rectangle,
        (-300.0, 100.0),
        (100.0, 210.0),
    );
    let drawn = area(shape(&window, clip));
    assert!(close(drawn.center, (-100.0, 155.0)), "{drawn:?}");
    assert!(close(drawn.size, (400.0, 110.0)), "{drawn:?}");
    assert_eq!(shapes(&window).len(), 1, "за время протяжки клип один");
    assert!(
        window.harness.query_by_label("Draw a shape").is_none(),
        "инструмент служит для одной фигуры"
    );
    undo(&mut window);
    assert!(shapes(&window).is_empty());
}

#[test]
fn a_click_with_the_tool_puts_a_usual_shape_there() {
    let mut window = open();
    window.click("Draw: Star");
    let place = on_screen(&window, 200.0, -120.0);
    window.click_at(place, PRIMARY, Modifiers::NONE);
    window.settle();
    let star = shapes(&window)[0];
    assert_eq!(star.shape().unwrap().kind(), ShapeKind::Star);
    assert!(close(area(star).center, (200.0, -120.0)));
}

/// Плитка кладёт фигуру в середину, а Escape убирает взятый инструмент, не трогая монтаж.
#[test]
fn a_tile_puts_a_shape_in_the_middle_and_escape_drops_the_tool() {
    let mut window = open();
    window.click("Callout");
    let callout = shapes(&window)[0];
    assert_eq!(area(callout).center, MaskVector::ZERO);
    window.click("Draw: Ellipse");
    assert!(window.harness.query_by_label("Draw a shape").is_some());
    window.press(Modifiers::NONE, Key::Escape);
    window.settle();
    assert!(window.harness.query_by_label("Draw a shape").is_none());
    assert_eq!(shapes(&window).len(), 1);
    // На другой вкладке кнопок рисования нет.
    window.app().state.library.select_tab(LibraryTab::Media);
    window.settle();
    assert!(window.harness.query_by_label("Draw: Ellipse").is_none());
}

/// Рамка меняет саму фигуру: масштаб прежний, противоположный край стоит.
#[test]
fn the_frame_resizes_the_shape_itself() {
    let mut window = open();
    let clip = draw(
        &mut window,
        ShapeKind::Rectangle,
        (-200.0, -100.0),
        (200.0, 100.0),
    );
    let step = Vec2::new(90.0, 0.0) * points(&window);
    let right = center(&window, "Shape: right");
    drag(&mut window, right, step);
    window.settle();
    let wide = area(shape(&window, clip));
    assert!(close(wide.size, (490.0, 200.0)), "{wide:?}");
    assert!(
        close(wide.center, (45.0, 0.0)),
        "левый край стоит: {wide:?}"
    );
    assert_eq!(shape(&window, clip).style().scale_x(), 100.0);

    // С Shift угол держит пропорции, с Alt стоит середина.
    let corner = center(&window, "Shape: bottom right");
    let keys = Modifiers::SHIFT | Modifiers::ALT;
    let step = Vec2::new(49.0, 0.0) * points(&window);
    drag_with(&mut window, corner, step, keys);
    let grown = area(shape(&window, clip));
    assert!(close(grown.center, (45.0, 0.0)), "{grown:?}");
    assert!(
        (grown.size.x / grown.size.y - 2.45).abs() < 0.03,
        "{grown:?}"
    );
    assert!(grown.size.x > 570.0, "{grown:?}");
}

#[test]
fn a_dot_rounds_every_corner_and_with_alt_only_its_own() {
    let mut window = open();
    let clip = draw(
        &mut window,
        ShapeKind::Rectangle,
        (-300.0, -200.0),
        (300.0, 200.0),
    );
    let by = Vec2::new(40.0, 40.0) * points(&window);
    let dot = center(&window, "Round the top left corner");
    drag(&mut window, dot, by);
    window.settle();
    let constant = |window: &Window, knob: ShapeKnob| {
        let shape = shape(window, clip).shape().unwrap();
        shape.constant(knob.id()).cloned().unwrap()
    };
    let radius = constant(&window, ShapeKnob::Corners).number().unwrap();
    assert!(radius > 30.0, "{radius}");
    let dot = center(&window, "Round the bottom right corner");
    drag_with(&mut window, dot, -by, Modifiers::ALT);
    assert_eq!(
        constant(&window, ShapeKnob::EachCorner),
        KnobValue::Flag(true)
    );
    let KnobValue::Vector4(radii) = constant(&window, ShapeKnob::CornerRadii) else {
        panic!("четыре угла");
    };
    assert_eq!([radii[0], radii[1], radii[3]], [radius; 3]);
    assert!(radii[2] > radius + 30.0, "{radii:?}");
}

/// Край прилип к середине кадра, а с зажатым Ctrl встал ровно туда, куда показали.
#[test]
fn a_moved_shape_sticks_to_the_middle_of_the_frame() {
    let mut window = open();
    let clip = draw(
        &mut window,
        ShapeKind::Rectangle,
        (-320.0, 60.0),
        (-120.0, 160.0),
    );
    let place = |window: &Window| area(shape(window, clip)).center;
    let start = on_screen(&window, place(&window).x, place(&window).y);
    // До середины не хватает пяти точек экрана.
    let short = 5.0 / points(&window);
    let by = Vec2::new((-place(&window).x - short) * points(&window), 0.0);
    drag(&mut window, start, by);
    window.settle();
    assert!(place(&window).x.abs() < 0.01, "{:?}", place(&window));
    undo(&mut window);
    drag_with(&mut window, start, by, Modifiers::CTRL | Modifiers::COMMAND);
    assert!(
        (place(&window).x + short).abs() < 1.5,
        "{:?}",
        place(&window)
    );
}

/// У фигуры в инспекторе свои ручки; ромбик у высоты ставит ключ, и рамка пишет уже в ключи.
#[test]
fn the_inspector_shows_the_shape_and_its_height_takes_keys() {
    let mut window = open();
    let clip = draw(
        &mut window,
        ShapeKind::Rectangle,
        (-200.0, -100.0),
        (200.0, 100.0),
    );
    assert!(text_center(&window.harness.output().shapes, "Shape").is_some());
    window.click("Add Height keyframe at the playhead");
    let height = KeyframeParameter::Shape(ShapeKnob::Height.id());
    let keys = |window: &Window| {
        let track = shape(window, clip).keyframe_track(height);
        track.map_or(0, |track| track.keys().len())
    };
    assert_eq!(keys(&window), 1);
    window.seek(2.0);
    let top = center(&window, "Shape: top");
    let step = Vec2::new(0.0, -50.0) * points(&window);
    drag(&mut window, top, step);
    window.settle();
    assert_eq!(keys(&window), 2);
    let clip = shape(&window, clip);
    let at = super::editing_tests::seconds(2.0);
    let later = clip.shape_area(at, &ClipSights::default()).unwrap();
    assert!((later.size.y - 300.0).abs() < 4.0, "{later:?}");
    assert_eq!(later.center, MaskVector::ZERO, "растёт от точки вращения");
}

/// Конец линии в кадре проекта.
fn line_end(clip: &Clip, end: LineEnd) -> MaskVector {
    let place = clip.shape().unwrap().end_at(end, Time::ZERO);
    clip.style().on_frame(place)
}

/// Стрелку ведут от точки к точке, потом тянут за конец и гнут за середину. Другой конец стоит.
#[test]
fn an_arrow_is_drawn_pulled_and_bent() {
    let mut window = open();
    let clip = draw(
        &mut window,
        ShapeKind::Arrow,
        (-400.0, 200.0),
        (200.0, -100.0),
    );
    let ends = |window: &Window| LineEnd::BOTH.map(|end| line_end(shape(window, clip), end));
    let [start, finish] = ends(&window);
    assert!(close(start, (-400.0, 200.0)), "{start:?}");
    assert!(close(finish, (200.0, -100.0)), "{finish:?}");
    assert_eq!(shapes(&window).len(), 1);

    let from = center(&window, "Line end");
    let by = Vec2::new(150.0, 170.0) * points(&window);
    drag(&mut window, from, by);
    window.settle();
    let [start, finish] = ends(&window);
    assert!(close(start, (-400.0, 200.0)), "{start:?}");
    assert!(close(finish, (350.0, 70.0)), "{finish:?}");

    let middle = center(&window, "Bend the line");
    let up = Vec2::new(0.0, -120.0) * points(&window);
    drag(&mut window, middle, up);
    window.settle();
    let bend = shape(&window, clip).shape().unwrap();
    let bend = bend.constant(ShapeKnob::Bend.id()).cloned();
    let Some(KnobValue::Vector2([across, down])) = bend else {
        panic!("{bend:?}");
    };
    assert!(
        across.abs() < 3.0 && (down + 120.0).abs() < 4.0,
        "{across} {down}"
    );
    // Вернули почти на прямую — изгиба нет совсем.
    let middle = center(&window, "Bend the line");
    drag(&mut window, middle, -up);
    window.settle();
    let bend = shape(&window, clip).shape().unwrap();
    assert_eq!(
        bend.constant(ShapeKnob::Bend.id()),
        Some(&KnobValue::Vector2([0.0, 0.0]))
    );
}

/// С Shift линия поворачивается через 45°, а с Alt растёт в обе стороны.
#[test]
fn modifiers_guide_a_new_line() {
    let mut window = open();
    let line = |window: &mut Window, modifiers| {
        window.click("Draw: Line");
        let from = on_screen(window, 0.0, 0.0);
        let by = Vec2::new(300.0, 40.0) * points(window);
        drag_with(window, from, by, modifiers);
        let clip = window.harness.state().state.selection().primary().unwrap();
        LineEnd::BOTH.map(|end| line_end(shape(window, clip), end))
    };
    let [start, finish] = line(&mut window, Modifiers::SHIFT);
    assert!((start.y - finish.y).abs() < 1.0, "{start:?} {finish:?}");
    let [start, finish] = line(&mut window, Modifiers::ALT);
    assert!(close(start, (-finish.x, -finish.y)), "{start:?} {finish:?}");
}

/// Перо: щелчок — угол, протяжка — изгиб, Backspace убирает точку, Enter кончает путь.
#[test]
fn the_pen_places_points_until_enter() {
    let mut window = open();
    window.click("Draw: Pen");
    let at = |window: &Window, x, y| on_screen(window, x, y);
    let first = at(&window, -300.0, 0.0);
    window.click_at(first, PRIMARY, Modifiers::NONE);
    let second = at(&window, 0.0, -200.0);
    let pull = Vec2::new(100.0, 0.0) * points(&window);
    drag(&mut window, second, pull);
    let third = at(&window, 300.0, 100.0);
    window.click_at(third, PRIMARY, Modifiers::NONE);
    let extra = at(&window, 100.0, 300.0);
    window.click_at(extra, PRIMARY, Modifiers::NONE);
    window.press(Modifiers::NONE, Key::Backspace);
    assert!(shapes(&window).is_empty(), "до конца это только черновик");
    window.press(Modifiers::NONE, Key::Enter);
    let made = shapes(&window);
    let [clip] = made[..] else {
        panic!("путь один: {}", made.len());
    };
    let path = clip.shape().unwrap().path().unwrap();
    let places: Vec<_> = path.points().iter().collect();
    assert_eq!(places.len(), 3);
    let place = |index: usize| clip.style().on_frame(places[index].position);
    assert!(close(place(0), (-300.0, 0.0)), "{:?}", place(0));
    assert!(close(place(1), (0.0, -200.0)), "{:?}", place(1));
    assert!(places[0].is_corner() && !places[1].is_corner());
    assert!(close(places[1].handle_out, (100.0, 0.0)));
    assert_eq!(window.harness.state().state.draw_tool.kind(), None);
    undo(&mut window);
    assert!(shapes(&window).is_empty(), "весь путь — один шаг истории");
}

/// Щелчок по первой точке замыкает путь, а его точку потом двигают.
#[test]
fn the_pen_closes_on_its_first_point_and_points_move() {
    let mut window = open();
    window.click("Draw: Pen");
    let corners = [
        (-200.0, 100.0),
        (200.0, 100.0),
        (0.0, -150.0),
        (-200.0, 100.0),
    ];
    for (x, y) in corners {
        let place = on_screen(&window, x, y);
        window.click_at(place, PRIMARY, Modifiers::NONE);
    }
    window.settle();
    let clip = shapes(&window)[0].id();
    let own = shape(&window, clip).shape().unwrap();
    assert_eq!(
        own.constant(ShapeKnob::Closed.id()),
        Some(&KnobValue::Flag(true))
    );
    assert_eq!(own.path().unwrap().points().len(), 3);
    let top = on_screen(&window, 0.0, -150.0);
    let by = Vec2::new(60.0, -50.0) * points(&window);
    drag(&mut window, top, by);
    window.settle();
    let clip = shape(&window, clip);
    let moved = clip.shape().unwrap().path().unwrap().points()[2];
    let moved = clip.style().on_frame(moved.position);
    assert!(close(moved, (60.0, -200.0)), "{moved:?}");
}

/// Концы выбирают одной кнопкой, а редкое не лезет на глаза, пока не раскроют «More».
#[test]
fn the_inspector_changes_the_ends_of_a_line() {
    let mut window = open();
    let clip = draw(&mut window, ShapeKind::Line, (-200.0, 0.0), (200.0, 0.0));
    let tips = |window: &Window| {
        let own = shape(window, clip).shape().unwrap();
        [ShapeKnob::TipStart, ShapeKnob::TipEnd].map(|knob| match own.constant(knob.id()) {
            Some(KnobValue::Choice(tip)) => tip.as_str(),
            other => panic!("{other:?}"),
        })
    };
    assert_eq!(tips(&window), ["none", "none"]);
    window.click("↔");
    window.settle();
    assert_eq!(tips(&window), ["arrow", "arrow"]);
    assert!(window.harness.query_by_label("Dashes").is_none());
    window.click("Show More settings");
    window.settle();
    assert!(window.harness.query_all_by_label_contains("Dashes").count() > 0);
}

/// Усы видны только у выбранной точки, и за них её гнут. А угол рамки растягивает путь без прыжка,
/// хотя сама ручка стоит чуть снаружи.
#[test]
fn a_path_is_bent_by_whiskers_and_stretched_by_its_frame() {
    let mut window = open();
    window.click("Draw: Pen");
    let first = on_screen(&window, -200.0, -100.0);
    window.click_at(first, PRIMARY, Modifiers::NONE);
    let second = on_screen(&window, 200.0, 100.0);
    let pull = Vec2::new(80.0, 0.0) * points(&window);
    drag(&mut window, second, pull);
    window.press(Modifiers::NONE, Key::Enter);
    let clip = shapes(&window)[0].id();
    let last = |window: &Window| {
        let path = shape(window, clip).shape().unwrap().path().unwrap();
        path.points()[1]
    };
    let whisker = "Bend after the point";
    assert!(window.harness.query_by_label(whisker).is_none());
    window.click_at(second, PRIMARY, Modifiers::NONE);
    let from = center(&window, whisker);
    let down = Vec2::new(0.0, 60.0) * points(&window);
    drag(&mut window, from, down);
    window.settle();
    let bent = last(&window);
    assert!(close(bent.handle_out, (80.0, 60.0)), "{bent:?}");
    let opposite = bent.handle_in.plus(bent.handle_out).length();
    let turned = bent.handle_in.x * bent.handle_out.y - bent.handle_in.y * bent.handle_out.x;
    assert!(
        turned.abs() < 50.0 && opposite < 30.0,
        "усы на одной прямой: {bent:?}"
    );

    let before = area(shape(&window, clip));
    let from = center(&window, "Shape: bottom right");
    let by = Vec2::new(100.0, 50.0) * points(&window);
    drag(&mut window, from, by);
    window.settle();
    let after = area(shape(&window, clip));
    let grown = after.size.minus(before.size);
    assert!(close(grown, (100.0, 50.0)), "{grown:?}");
    assert_eq!(shape(&window, clip).style().scale_x(), 100.0);
}

/// Точка пути, по которой щёлкнули, и есть выбранное: Delete убирает её, а не всю фигуру. Без двух точек пути нет, и
/// последние две не стираются.
#[test]
fn delete_takes_the_clicked_point_and_not_the_shape() {
    let mut window = open();
    window.click("Draw: Pen");
    let places = [
        (-200.0, -100.0),
        (0.0, 100.0),
        (200.0, -100.0),
        (300.0, 50.0),
    ];
    let places = places.map(|(x, y)| on_screen(&window, x, y));
    for place in places {
        window.click_at(place, PRIMARY, Modifiers::NONE);
    }
    window.press(Modifiers::NONE, Key::Enter);
    let clip = shapes(&window)[0].id();
    let count = |window: &Window| {
        let path = shape(window, clip).shape().unwrap().path().unwrap();
        path.points().len()
    };
    window.click_at(places[1], PRIMARY, Modifiers::NONE);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(count(&window), 3);
    // Место убранной точки заняла следующая, но её не выбирали.
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(count(&window), 3);
    window.click_at(places[3], PRIMARY, Modifiers::NONE);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(count(&window), 2);
    window.click_at(places[0], PRIMARY, Modifiers::NONE);
    window.app().state.last_notice = None;
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!((count(&window), shapes(&window).len()), (2, 1));
    assert!(window.app().state.last_notice.is_some(), "промолчали");
}

/// Точку убрали Alt+щелчком. На её номере теперь соседняя, но её не выбирали: Delete её не стирает.
#[test]
fn delete_does_not_take_the_neighbour_of_a_removed_point() {
    let places = [
        (-200.0, -100.0),
        (0.0, 100.0),
        (200.0, -100.0),
        (300.0, 50.0),
    ];
    let mut window = open();
    window.click("Draw: Pen");
    let places = places.map(|(x, y)| on_screen(&window, x, y));
    for place in places {
        window.click_at(place, PRIMARY, Modifiers::NONE);
    }
    window.press(Modifiers::NONE, Key::Enter);
    let clip = shapes(&window)[0].id();
    let count = |window: &Window| {
        let path = shape(window, clip).shape().unwrap().path().unwrap();
        path.points().len()
    };
    let slow: fn(&mut Window, Pos2) = |window, at| window.click_at(at, PRIMARY, Modifiers::ALT);
    // Нажал и отпустил за один кадр: выбрали и убрали одновременно.
    let quick: fn(&mut Window, Pos2) = |window, at| {
        window.harness.event(Event::PointerMoved(at));
        window.harness.run_steps(12);
        let events = [true, false].map(|pressed| Event::PointerButton {
            pos: at,
            button: PRIMARY,
            pressed,
            modifiers: Modifiers::ALT,
        });
        // Через `event` каждое событие получило бы свой кадр.
        window.harness.input_mut().events.extend(events);
        window.settle();
    };
    for (left, chosen, removed, click) in [(3, 1, 1, slow), (2, 2, 0, quick)] {
        window.click_at(places[chosen], PRIMARY, Modifiers::NONE);
        click(&mut window, places[removed]);
        assert_eq!(count(&window), left, "Alt+щелчок не убрал точку");
        assert_eq!(window.app().state.last_choice(), LastChoice::Nothing);
        window.app().state.last_notice = None;
        window.press(Modifiers::NONE, Key::Delete);
        assert_eq!((count(&window), shapes(&window).len()), (left, 1));
        assert!(window.app().state.last_notice.is_some(), "промолчали");
    }
}

/// Двойной щелчок по самой точке делает из угла изгиб, а из изгиба угол.
#[test]
fn a_double_click_on_a_point_bends_and_unbends_it() {
    let mut window = open();
    window.click("Draw: Pen");
    let places = [(-200.0, -100.0), (0.0, 100.0), (200.0, -100.0)];
    let places = places.map(|(x, y)| on_screen(&window, x, y));
    for place in places {
        window.click_at(place, PRIMARY, Modifiers::NONE);
    }
    window.press(Modifiers::NONE, Key::Enter);
    let clip = shapes(&window)[0].id();
    let corners = |window: &Window| {
        let path = shape(window, clip).shape().unwrap().path().unwrap();
        let points = path.points().iter();
        points.map(ContourPoint::is_corner).collect::<Vec<_>>()
    };
    assert_eq!(corners(&window), [true; 3]);
    double_click(&mut window, places[1]);
    assert_eq!(corners(&window), [true, false, true]);
    double_click(&mut window, places[1]);
    assert_eq!(corners(&window), [true; 3]);
}

/// Двойной щелчок по линии ставит на неё точку, а сам путь остаётся на месте.
#[test]
fn a_new_point_leaves_the_path_where_it_was() {
    let mut window = open();
    window.click("Draw: Pen");
    let first = on_screen(&window, -850.0, 278.0);
    window.click_at(first, PRIMARY, Modifiers::NONE);
    let second = on_screen(&window, -630.0, -270.0);
    let pull = Vec2::new(173.0, 25.0) * points(&window);
    drag(&mut window, second, pull);
    let third = on_screen(&window, -380.0, 302.0);
    let pull = Vec2::new(-124.0, 99.0) * points(&window);
    drag(&mut window, third, pull);
    window.press(Modifiers::NONE, Key::Enter);
    let clip = shapes(&window)[0].id();
    let ends = |window: &Window| {
        let clip = shape(window, clip);
        let path = clip.shape().unwrap().path().unwrap();
        let points = path.points();
        let place = |point: &ContourPoint| clip.style().on_frame(point.position);
        [place(&points[0]), place(points.last().unwrap())]
    };
    let before = ends(&window);
    let own = shape(&window, clip);
    let path = own.shape().unwrap().path().unwrap();
    let points = path.points();
    let on_line = own
        .style()
        .on_frame(points[1].place_toward(&points[2], 0.6));
    let at = on_screen(&window, on_line.x, on_line.y);
    window.click_at(at, PRIMARY, Modifiers::NONE);
    assert_eq!(ends(&window), before, "щелчок только выбирает");
    double_click(&mut window, at);
    let own = shape(&window, clip).shape().unwrap().path().unwrap();
    assert_eq!(own.points().len(), 4);
    let after = ends(&window);
    for (one, other) in before.iter().zip(after) {
        assert!(one.minus(other).length() < 0.5, "{before:?} {after:?}");
    }
}

/// В узком окне все кнопки не помещаются: остаются главные, а не пропадают все сразу.
#[test]
fn a_narrow_window_keeps_the_main_drawing_buttons() {
    let mut window = open();
    let has = |window: &Window, name: &str| window.harness.query_by_label(name).is_some();
    assert!(has(&window, "Draw: Star") && has(&window, "Draw: Pen"));
    window.harness.set_size(Vec2::new(1440.0, 900.0));
    window.settle();
    assert!(!has(&window, "Draw: Star"));
    for name in ["Draw: Rectangle", "Draw: Arrow", "Draw: Pen"] {
        assert!(has(&window, name), "{name}");
    }
}

/// Круг становится звездой: ключ на Kind, другой вид позже — и между ними фигура на полпути.
#[test]
fn a_circle_becomes_a_star_by_two_clicks() {
    let mut window = open();
    let clip = draw(
        &mut window,
        ShapeKind::Ellipse,
        (-200.0, -200.0),
        (200.0, 200.0),
    );
    window.seek(0.0);
    window.click("Add Kind keyframe at the playhead");
    window.seek(2.0);
    let role = egui::accesskit::Role::ComboBox;
    let lists = window.harness.get_all_by_role(role);
    let list = lists
        .into_iter()
        .find(|list| list.accesskit_node().value().as_deref() == Some("Ellipse"));
    list.unwrap().click();
    window.settle();
    // Такая же подпись есть и у плитки в библиотеке: строка меню — последняя.
    let rows = window.harness.get_all_by_label("Star");
    rows.last().unwrap().click();
    window.settle();
    let kind_at = |window: &Window, at: f64| {
        let shape = shape(window, clip).shape().unwrap();
        shape.kind_at(super::editing_tests::seconds(at))
    };
    assert_eq!(kind_at(&window, 0.0), ShapeKind::Ellipse);
    assert_eq!(kind_at(&window, 2.0), ShapeKind::Star);
    let own = shape(&window, clip).shape().unwrap();
    let (still, middle) = (&Default::default(), super::editing_tests::seconds(1.0));
    let form = own.form_at(middle, MaskVector::ZERO, still);
    assert!(matches!(form.figure, figures::Figure::Between(_)));
}

/// Точку только что поставили на линию: она и выбрана, и Delete убирает её, а не всю фигуру.
#[test]
fn a_point_just_placed_is_the_one_delete_takes() {
    let mut window = open();
    window.click("Draw: Pen");
    let places = [(-200.0, -100.0), (0.0, 100.0), (200.0, -100.0)];
    let places = places.map(|(x, y)| on_screen(&window, x, y));
    for place in places {
        window.click_at(place, PRIMARY, Modifiers::NONE);
    }
    window.press(Modifiers::NONE, Key::Enter);
    let clip = shapes(&window)[0].id();
    let drawn = |window: &Window| shape(window, clip).shape().unwrap().path().unwrap();
    double_click(&mut window, places[1].lerp(places[2], 0.5));
    let placed = drawn(&window);
    assert_eq!(placed.points().len(), 4);
    let last = window.app().state.last_choice();
    assert_eq!(last, LastChoice::Knot { clip, index: 2 });
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(Some(drawn(&window)), placed.without_point(2));
}

/// Поверх кадра открыта справка. Нажатие в ней приходится на точку пути под ней, но достаётся справке: выбран по-прежнему клип.
#[test]
fn a_press_in_a_window_above_does_not_choose_the_point_below() {
    let mut window = open();
    window.click("Draw: Pen");
    // Справка стоит посередине окна: одна из точек под ней.
    let middle = Pos2::new(850.0, 550.0);
    let first = on_screen(&window, -300.0, -200.0);
    for place in [first, middle] {
        window.click_at(place, PRIMARY, Modifiers::NONE);
    }
    window.press(Modifiers::NONE, Key::Enter);
    let clip = shapes(&window)[0].id();
    assert_eq!(window.app().state.last_choice(), LastChoice::Clips);
    window.app().state.set_shortcuts_open(true);
    window.settle();
    let above = window.harness.ctx.layer_id_at(middle).unwrap();
    assert_ne!(
        above.order,
        egui::Order::Background,
        "справки над точкой нет"
    );
    window.click_at(middle, PRIMARY, Modifiers::NONE);
    assert_eq!(window.app().state.last_choice(), LastChoice::Clips);
    window.app().state.set_shortcuts_open(false);
    window.settle();
    window.click_at(middle, PRIMARY, Modifiers::NONE);
    let last = window.app().state.last_choice();
    assert_eq!(last, LastChoice::Knot { clip, index: 1 }, "без справки");
}

/// Усов у угловой точки нет, но выбранную всё равно видно: она нарисована не так, как соседние.
#[test]
fn a_chosen_corner_is_painted_apart() {
    let mut window = open();
    window.click("Draw: Pen");
    let places = [(-200.0, -100.0), (0.0, 100.0), (200.0, -100.0)];
    let places = places.map(|(x, y)| on_screen(&window, x, y));
    for place in places {
        window.click_at(place, PRIMARY, Modifiers::NONE);
    }
    window.press(Modifiers::NONE, Key::Enter);
    window.click_at(places[1], PRIMARY, Modifiers::NONE);
    // Рука ушла: под ней точка светилась бы и невыбранной.
    window
        .harness
        .event(Event::PointerMoved(Pos2::new(5.0, 5.0)));
    window.settle();
    let inks = |window: &Window, at: Pos2| {
        let shapes = window.harness.output().shapes.iter();
        let inks = shapes.filter_map(|clipped| match &clipped.shape {
            egui::Shape::Circle(circle) if circle.center.distance(at) < 1.0 => Some(circle.fill),
            _ => None,
        });
        inks.collect::<Vec<_>>()
    };
    let [first, chosen, last] = places.map(|at| inks(&window, at));
    assert_eq!(first, last);
    assert_eq!(first.len(), chosen.len());
    assert_ne!(first, chosen, "выбранную не отличить");
}
