//! Фигуры глазами человека: рисование мышью, ручки в кадре, направляющие и инспектор.
use super::editing_tests::{PRIMARY, Window};
use super::mask_tests::drag;
use super::sound_tests::undo;
use super::tests::text_center;
use crate::library::LibraryTab;
use crate::model::{
    ids::ClipId,
    keyframe::KeyframeParameter,
    mask::MaskVector,
    project::{Clip, LaidArea, TrackKind},
    shape::{ShapeKind, ShapeKnob},
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;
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
    let area = clip.shape_area(clip.start()).unwrap();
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

fn points(window: &Window) -> f32 {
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
    let later = clip.shape_area(super::editing_tests::seconds(2.0)).unwrap();
    assert!((later.size.y - 300.0).abs() < 4.0, "{later:?}");
    assert_eq!(later.center, MaskVector::ZERO, "растёт от точки вращения");
}
