//! Зоны копий на кадре: сплошная линия — где зона действует целиком, пунктир — где кончается.
//!
//! Зону ведут за середину, размер меняют за край, а мягкость — за внутреннюю линию. Пока зона открыта в
//! инспекторе, у неё видны все ручки, у остальных — только середина: щелчок по ней открывает зону.
use super::{canvas::overlay_name, path_canvas::Stage};
use crate::{
    editor::{
        EditorAction, EditorCommand, copies_edit::command_for_copies, style_edit::EditMoment,
    },
    model::{
        copies::{Zone, ZoneKnob, ZoneShape},
        mask::MaskVector,
    },
    state::{
        UiState,
        canvas::ProjectPoint,
        last_choice::LastChoice,
        zone_desk::{ZoneGrip, ZoneHold},
    },
};
use egui::{Color32, CursorIcon, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use property::KnobValue;

/// Во сколько прямых рисуется круг: на глаз он уже гладкий.
const CIRCLE_STEPS: u16 = 72;
const DASH: f32 = 5.0;

pub(super) fn show(ui: &mut Ui, stage: &Stage<'_>, state: &mut UiState) -> Vec<EditorAction> {
    let clip = stage.clip;
    let Some(copies) = clip.copies() else {
        return Vec::new();
    };
    let zones = copies.zones_at(clip.local_time(stage.at));
    let is_held = state.zones.grip().is_some();
    // Во время показа линии закрывали бы картинку, а руку, которая ведёт зону под запись, бросать нельзя.
    if zones.is_empty() || (state.player.is_playing() && !is_held) {
        return Vec::new();
    }
    let mut actions = Vec::new();
    let open = state.zones.open_of(clip);
    if let Some(zone) = zones.iter().find(|zone| Some(zone.number) == open) {
        outline(stage, zone);
        state.see(LastChoice::Zone {
            clip: clip.id(),
            zone: zone.number,
        });
        for hold in [ZoneHold::Edge, ZoneHold::Soft] {
            handle(ui, stage, state, (zone, hold), &mut actions);
        }
    }
    // Середины стоят поверх краёв: за них берутся чаще всего.
    for zone in &zones {
        handle(ui, stage, state, (zone, ZoneHold::Middle), &mut actions);
    }
    follow_hand(ui, stage, state, &mut actions);
    actions
}

/// Точка клипа на экране.
fn on_screen(stage: &Stage<'_>, place: MaskVector) -> Pos2 {
    let shown = stage.clip.shown_style_at(stage.at, stage.sights);
    let MaskVector { x, y } = shown.on_frame(place);
    stage.viewport.project_to_viewport(ProjectPoint { x, y })
}

/// Где стоит ручка, в точках клипа. Большая зона уходит за кадр, поэтому из нескольких мест берётся первое,
/// которое видно.
fn place_of(stage: &Stage<'_>, zone: &Zone, hold: ZoneHold) -> MaskVector {
    // У круга край держат сбоку, у прямоугольника — за угол: так меняются обе стороны.
    let ways: [(f32, f32); 4] = match zone.shape {
        ZoneShape::Circle { .. } => [(1.0, 0.0), (-1.0, 0.0), (0.0, -1.0), (0.0, 1.0)],
        ZoneShape::Box { .. } => [(1.0, 1.0), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0)],
    };
    let reach = zone.reach();
    // Мягкость стоит напротив края: у резкой зоны обе линии совпадают, а ручки — нет.
    let share = match hold {
        ZoneHold::Middle => return zone.place,
        ZoneHold::Edge => 1.0,
        ZoneHold::Soft => zone.soft - 1.0,
    };
    let places = ways.map(|(x, y)| {
        let way = MaskVector::new(reach.x * x, reach.y * y);
        zone.place.plus(way.times(share))
    });
    let is_seen = |place: &&MaskVector| stage.area.contains(on_screen(stage, **place));
    *places.iter().find(is_seen).unwrap_or(&places[0])
}

fn outline(stage: &Stage<'_>, zone: &Zone) {
    let theme = &stage.config.theme;
    let reach = zone.reach();
    let line = |share: f32| -> Vec<Pos2> {
        let around = |x: f32, y: f32| {
            let way = MaskVector::new(reach.x * x, reach.y * y).times(share);
            on_screen(stage, zone.place.plus(way))
        };
        match zone.shape {
            ZoneShape::Circle { .. } => (0..=CIRCLE_STEPS)
                .map(|step| {
                    let turn = f32::from(step) / f32::from(CIRCLE_STEPS) * std::f32::consts::TAU;
                    around(turn.cos(), turn.sin())
                })
                .collect(),
            ZoneShape::Box { .. } => {
                let corners = [
                    (-1.0, -1.0),
                    (1.0, -1.0),
                    (1.0, 1.0),
                    (-1.0, 1.0),
                    (-1.0, -1.0),
                ];
                corners.map(|(x, y)| around(x, y)).into()
            }
        }
    };
    let (outer, inner) = (line(1.0), line(1.0 - zone.soft));
    // Линии светлые: новые фигуры залиты цветом акцента, и на них он потерялся бы.
    for (width, ink) in [(3.0, theme.overlay_bg), (1.5, theme.overlay_text)] {
        let stroke = Stroke::new(width, ink);
        stage
            .painter
            .extend(Shape::dashed_line(&outer, stroke, DASH, DASH));
        stage.painter.add(Shape::line(inner.clone(), stroke));
    }
}

fn handle(
    ui: &Ui,
    stage: &Stage<'_>,
    state: &mut UiState,
    (zone, hold): (&Zone, ZoneHold),
    actions: &mut Vec<EditorAction>,
) {
    let Some(copies) = stage.clip.copies() else {
        return;
    };
    let place = place_of(stage, zone, hold);
    let center = on_screen(stage, place);
    if !center.is_finite() {
        return;
    }
    let look = &stage.config.layout.motion_path;
    let name = match hold {
        ZoneHold::Middle => "on the picture",
        ZoneHold::Edge => "edge",
        ZoneHold::Soft => "soft edge",
    };
    let owner = (stage.clip.id().value(), zone.number.value(), name);
    let response = ui.interact(
        Rect::from_center_size(center, Vec2::splat(look.point_reach * 2.0)).intersect(stage.area),
        ui.make_persistent_id(("copies-zone", owner)),
        Sense::click_and_drag(),
    );
    overlay_name(
        &response,
        &format!("{} {name}", copies.zone_name(zone.number)),
    );
    let is_active = response.hovered() || response.dragged();
    paint(stage, center, hold, is_active);
    if is_active {
        ui.ctx().set_cursor_icon(if response.dragged() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        });
    }
    if response.clicked() {
        state.choose_zone(stage.clip.id(), zone.number);
    }
    if response.drag_started_by(PointerButton::Primary)
        && let Some(pressed) = ui.input(|input| input.pointer.press_origin())
    {
        let shown = stage.clip.shown_style_at(stage.at, stage.sights);
        state.hold_zone(ZoneGrip {
            clip: stage.clip.clone(),
            zone: zone.number,
            hold,
            offset: shown.on_frame(place).minus(under(stage, pressed)),
        });
        actions.push(EditorAction::BeginGesture);
    }
}

/// Точка кадра под указателем.
fn under(stage: &Stage<'_>, pointer: Pos2) -> MaskVector {
    let ProjectPoint { x, y } = stage.viewport.viewport_to_project(pointer);
    MaskVector::new(x, y)
}

fn paint(stage: &Stage<'_>, center: Pos2, hold: ZoneHold, is_active: bool) {
    let theme = &stage.config.theme;
    let radius = stage.config.layout.motion_path.pin_radius;
    let radius = match hold {
        ZoneHold::Middle => radius,
        ZoneHold::Edge | ZoneHold::Soft => radius - 1.0,
    };
    let ink = |is_on: bool| -> Color32 {
        if is_on {
            theme.accent
        } else {
            theme.overlay_text
        }
    };
    stage
        .painter
        .circle_filled(center, radius + 1.5, theme.overlay_bg);
    stage.painter.circle_filled(center, radius, ink(is_active));
}

fn follow_hand(ui: &Ui, stage: &Stage<'_>, state: &mut UiState, actions: &mut Vec<EditorAction>) {
    let Some(grip) = state.zones.grip() else {
        return;
    };
    if grip.clip.id() != stage.clip.id() {
        return;
    }
    let (pointer, is_down) =
        ui.input(|input| (input.pointer.latest_pos(), input.pointer.primary_down()));
    if let Some(pointer) = pointer {
        let hand = under(stage, pointer).plus(grip.offset);
        let command = led(stage, grip, hand);
        actions.push(command.map_or(EditorAction::PreviewNothing, EditorAction::Preview));
    }
    if !is_down {
        state.zones.release();
        actions.push(EditorAction::CommitGesture);
    }
}

/// Правка, после которой ручка стоит в точке кадра `hand`. `None` — она там и стоит.
fn led(stage: &Stage<'_>, grip: &ZoneGrip, hand: MaskVector) -> Option<EditorCommand> {
    let clip = &grip.clip;
    let zones = clip.copies()?.zones_at(clip.local_time(stage.at));
    let zone = zones.into_iter().find(|zone| zone.number == grip.zone)?;
    let place = clip.shown_style_at(stage.at, stage.sights).untouched(hand);
    let way = place.minus(zone.place);
    let (knob, value) = match (grip.hold, zone.shape) {
        (ZoneHold::Middle, _) => {
            let place = [place.x.round(), place.y.round()];
            (ZoneKnob::Place, KnobValue::Vector2(place))
        }
        (ZoneHold::Edge, ZoneShape::Circle { .. }) => {
            (ZoneKnob::Radius, KnobValue::Number(way.length().round()))
        }
        (ZoneHold::Edge, ZoneShape::Box { .. }) => {
            let sides = [way.x, way.y].map(|half| (half.abs() * 2.0).round());
            (ZoneKnob::Sides, KnobValue::Vector2(sides))
        }
        (ZoneHold::Soft, shape) => {
            let reach = zone.reach();
            let share = match shape {
                ZoneShape::Circle { radius } => way.length() / radius.max(1.0),
                ZoneShape::Box { .. } => {
                    let along = [way.x / reach.x.max(1.0), way.y / reach.y.max(1.0)];
                    along[0].abs().max(along[1].abs())
                }
            };
            let soft = (1.0 - share.clamp(0.0, 1.0)) * 100.0;
            (ZoneKnob::Soft, KnobValue::Number(soft.round()))
        }
    };
    let moment = EditMoment::new(stage.document, stage.at);
    command_for_copies(clip, knob.id(zone.number), &value, moment)
}
