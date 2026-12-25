//! Булавки глазами человека: щелчки по кадру, протяжка, ключи и Delete.
use super::{editing_tests::Window, mask_tests::drag};
use crate::{
    library::LibraryTab,
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        mask::MaskVector,
        pins::{PinKnob, PinPlace},
        project::Clip,
        shape::ShapeKind,
    },
};
use egui::{Key, Modifiers, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;

/// Прямоугольник посередине кадра и открытый инструмент булавок.
fn pinning() -> (Window, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1700.0, 1300.0));
    window.app().state.library.select_tab(LibraryTab::Graphics);
    window.settle();
    window.app().create_shape(ShapeKind::Rectangle);
    window.settle();
    let clip = window.harness.state().state.selection().clips()[0];
    window.harness.get_by_label("Add pins").click();
    window.settle();
    assert_eq!(window.app().state.pin_tool.clip(), Some(clip));
    (window, clip)
}

fn clip(window: &Window, clip: ClipId) -> &Clip {
    window.harness.state().document().clip(clip).unwrap()
}

fn places(window: &Window, id: ClipId) -> Vec<PinPlace> {
    let at = window.harness.state().state.player.playhead();
    let clip = clip(window, id);
    clip.pins().unwrap().places_at(clip.local_time(at))
}

/// Точка окна на `aside` точек от середины кадра.
fn on_frame(window: &Window, aside: Vec2) -> Pos2 {
    let frame = window.harness.get_by_label("Pins on the frame").rect();
    frame.center() + aside
}

fn click(window: &mut Window, at: Pos2) {
    for pressed in [true, false] {
        let events = [
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ];
        for event in events {
            window.harness.event(event);
        }
        window.harness.run_steps(1);
    }
    window.settle();
}

fn pin(window: &mut Window, aside: Vec2) {
    let at = on_frame(window, aside);
    click(window, at);
}

const LEFT: Vec2 = Vec2::new(-40.0, 0.0);
const RIGHT: Vec2 = Vec2::new(40.0, 0.0);

/// Два щелчка — две булавки. Правую тянут вниз: она под рукой, левая на месте, и всё это одна запись
/// в истории.
#[test]
fn a_dragged_pin_bends_the_picture() {
    let (mut window, clip) = pinning();
    pin(&mut window, LEFT);
    pin(&mut window, RIGHT);
    let before = places(&window, clip);
    assert_eq!(before.len(), 2);
    assert!(before.iter().all(|pin| pin.place == pin.rest));
    let from = on_frame(&window, RIGHT);
    drag(&mut window, from, Vec2::new(0.0, 60.0));
    let after = places(&window, clip);
    assert_eq!(after[0], before[0], "левая осталась");
    assert_eq!(after[1].rest, before[1].rest, "место на картинке прежнее");
    let moved = after[1].place.minus(before[1].place);
    assert!(moved.x.abs() < 1.0 && moved.y > 60.0, "{moved:?}");
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(places(&window, clip), before);
}

/// Ромбик у Position, другое время — и протяжка ставит второй ключ, а не двигает булавку насовсем.
#[test]
fn a_pin_with_keys_is_animated_by_hand() {
    let (mut window, clip) = pinning();
    pin(&mut window, LEFT);
    pin(&mut window, RIGHT);
    let diamond = "Add Pin 2: Position keyframe at the playhead";
    window.harness.get_by_label(diamond).click();
    window.settle();
    let shift = {
        let chosen = window.harness.state().state.pin_tool.chosen().unwrap();
        KeyframeParameter::Pin(PinKnob::Shift(chosen).id())
    };
    let keys = |window: &Window| {
        let clip = window.harness.state().document().clip(clip).unwrap();
        clip.keyframe_track(shift)
            .map_or(0, |track| track.keys().len())
    };
    assert_eq!(keys(&window), 1);
    window.seek(1.0);
    let from = on_frame(&window, RIGHT);
    drag(&mut window, from, Vec2::new(30.0, 40.0));
    assert_eq!(keys(&window), 2);
    let bent = places(&window, clip)[1];
    assert_ne!(bent.place, bent.rest);
    window.seek(0.0);
    let start = places(&window, clip)[1];
    assert_eq!(start.place, start.rest);
}

/// Первый ключ добавляет строку в Transform, но ромбик остаётся под рукой: второй щелчок в ту же точку
/// снимает ключ, а не попадает в корзину булавки.
#[test]
fn the_diamond_stays_under_the_pointer() {
    let (mut window, clip) = pinning();
    pin(&mut window, LEFT);
    window.harness.set_size(Vec2::new(1700.0, 700.0));
    window.settle();
    let add = "Add Pin 1: Position keyframe at the playhead";
    window.harness.get_by_label(add).scroll_to_me();
    window.settle();
    let at = window.harness.get_by_label(add).rect().center();
    click(&mut window, at);
    assert!(window.harness.query_by_label("Motion blur").is_some());
    let place = KeyframeParameter::Pin(PinKnob::Shift(places(&window, clip)[0].number).id());
    let is_keyed = |window: &Window| {
        let clip = window.harness.state().document().clip(clip).unwrap();
        clip.keyframe_track(place)
            .is_some_and(|track| !track.keys().is_empty())
    };
    assert!(is_keyed(&window));
    click(&mut window, at);
    assert_eq!(places(&window, clip).len(), 1, "булавка на месте");
    assert!(!is_keyed(&window));
}

/// Delete вынимает выбранную булавку, а не клип; Escape закрывает инструмент, и тогда Delete снова
/// относится к клипу.
#[test]
fn delete_takes_the_pin_and_not_the_clip() {
    let (mut window, clip) = pinning();
    pin(&mut window, LEFT);
    pin(&mut window, RIGHT);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(places(&window, clip).len(), 1);
    window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(window.app().state.pin_tool.clip(), None);
    window.press(Modifiers::NONE, Key::Delete);
    assert!(window.app().document().clip(clip).is_none());
}

/// Одну булавку крутят в инспекторе, и на кадр уходит уже согнутая картинка.
#[test]
fn a_turned_pin_reaches_the_frame() {
    let (mut window, id) = pinning();
    pin(&mut window, Vec2::ZERO);
    let turn = PinKnob::Turn(window.app().state.pin_tool.chosen().unwrap());
    let edit = crate::editor::PinEdit::Values([(turn.id(), 90.0.into())].into());
    let command = crate::editor::EditorCommand::EditPins { clip: id, edit };
    window
        .app()
        .apply_actions(vec![crate::editor::EditorAction::Command(command)]);
    window.settle();
    let own = clip(&window, id).shape().unwrap().own_area().size;
    assert!(own.x > own.y, "прямоугольник лежит");
    // Стоймя он достаёт выше своего прежнего края и уже не достаёт до прежних боков.
    let [side, above] = [
        MaskVector::new(own.x * 0.45, 0.0),
        MaskVector::new(0.0, own.x * 0.45),
    ]
    .map(|place| super::matte_tests::color_at(&mut window, place));
    assert_eq!(side, [0, 0, 0]);
    assert_ne!(above, [0, 0, 0]);
}
