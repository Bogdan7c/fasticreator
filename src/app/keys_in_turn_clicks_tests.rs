//! Щелчки в очереди: что чувствуют настоящие области egui, когда всё пришло разом в медленном кадре.
use super::*;
use egui::{
    Id, Modifiers, PointerButton, Pos2, Rect, Sense, TouchDeviceId, TouchId, TouchPhase, vec2,
};

/// Середины двух областей, далеко друг от друга.
const LEFT: Pos2 = Pos2::new(30.0, 30.0);
const RIGHT: Pos2 = Pos2::new(300.0, 30.0);

/// Что досталось левой и правой областям за все кадры.
#[derive(Default)]
struct Felt {
    clicks: [u32; 2],
    double: bool,
    triple: bool,
    dragged: [bool; 2],
    /// За сколько кадров разобрали всё пришедшее.
    frames: usize,
}

fn button(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn click(at: Pos2) -> [Event; 3] {
    [Event::PointerMoved(at), button(at, true), button(at, false)]
}

/// Касание пальцем так, как его присылает egui-winit: само касание и подставная мышь за ним.
fn tap(at: Pos2) -> Vec<Event> {
    let touch = |phase| Event::Touch {
        device_id: TouchDeviceId(1),
        id: TouchId(1),
        phase,
        pos: at,
        force: None,
    };
    let mut events = vec![touch(TouchPhase::Start)];
    events.extend([Event::PointerMoved(at), button(at, true)]);
    events.extend([
        touch(TouchPhase::End),
        button(at, false),
        Event::PointerGone,
    ]);
    events
}

/// Каждый кадр идёт полсекунды: разнесённые по кадрам щелчки двойным уже не стали бы.
fn feel(events: Vec<Event>) -> Felt {
    let context = Context::default();
    install(&context);
    let mut felt = Felt::default();
    let mut incoming = events;
    // Нулевой кадр раскладывает области, дальше приходит ввод.
    for frame in 0..10_u8 {
        let input = RawInput {
            time: Some(f64::from(frame) * 0.5),
            events: if frame == 1 {
                std::mem::take(&mut incoming)
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        context
            .run_ui(input, |ui| {
                for (side, middle) in [LEFT, RIGHT].into_iter().enumerate() {
                    let area = Rect::from_center_size(middle, vec2(40.0, 40.0));
                    let area = ui.interact(area, Id::new(side), Sense::click_and_drag());
                    felt.clicks[side] += u32::from(area.clicked());
                    felt.double |= area.double_clicked();
                    felt.triple |= area.triple_clicked();
                    felt.dragged[side] |= area.dragged();
                }
            })
            .drop_without_applying_deltas();
        // Кадры считают до опустевшей очереди. Пустые после неё нужны: протяжку egui видит не в кадре нажатия.
        if frame >= 1 && felt.frames == 0 && !is_waiting(&context) {
            felt.frames = usize::from(frame);
        }
    }
    felt
}

#[test]
fn clicks_in_different_places_each_reach_their_own() {
    let felt = feel([click(LEFT), click(RIGHT)].concat());
    assert_eq!(felt.clicks, [1, 1]);
    assert_eq!(felt.frames, 2);
}

/// Двойной и тройной щелчок делаются в одном месте и идут тем же кадром, что и прежде.
#[test]
fn double_and_triple_clicks_stay_whole() {
    let felt = feel([click(LEFT), click(LEFT)].concat());
    assert!(felt.double);
    assert_eq!(felt.frames, 1);
    let felt = feel([click(LEFT), click(LEFT), click(LEFT)].concat());
    assert!(felt.triple);
    assert_eq!(felt.frames, 1);
}

/// Рука дрожит и между щелчками двойного: от этого он не разваливается.
#[test]
fn a_shaking_hand_still_double_clicks() {
    let shaken = LEFT + vec2(2.0, 1.0);
    let mut events = click(LEFT).to_vec();
    events.push(Event::PointerMoved(shaken));
    events.extend(click(shaken));
    let felt = feel(events);
    assert!(felt.double);
    assert_eq!(felt.frames, 1);
}

/// Дрожь между нажатием и отпусканием — всё ещё щелчок, и по кадрам его не разносят: долгий кадр между ними сделал бы из щелчка удержание.
#[test]
fn a_shaking_click_stays_in_one_frame() {
    let shaken = LEFT + vec2(2.0, 1.0);
    let mut events = vec![Event::PointerMoved(LEFT), button(LEFT, true)];
    events.extend([Event::PointerMoved(shaken), button(shaken, false)]);
    let felt = feel(events);
    assert_eq!(felt.clicks, [1, 0]);
    assert_eq!(felt.frames, 1);
}

#[test]
fn a_drag_started_right_after_a_click_takes_its_own_area() {
    let away = RIGHT + vec2(15.0, 0.0);
    let mut events = click(LEFT).to_vec();
    events.extend([Event::PointerMoved(RIGHT), button(RIGHT, true)]);
    events.extend([Event::PointerMoved(away), button(away, false)]);
    let felt = feel(events);
    assert_eq!(felt.clicks, [1, 0]);
    assert_eq!(felt.dragged, [false, true]);
}

#[test]
fn taps_keep_their_places_and_a_double_tap_stays_double() {
    let felt = feel([tap(LEFT), tap(RIGHT)].concat());
    assert_eq!(felt.clicks, [1, 1]);
    let felt = feel([tap(LEFT), tap(LEFT)].concat());
    assert!(felt.double);
    assert_eq!(felt.frames, 1);
}
