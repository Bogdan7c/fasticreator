//! Точки пути в кадре: их двигают, гнут за усы, добавляют и убирают.
use super::{
    canvas::HANDLE_SIZE,
    line_canvas::on_screen,
    path_canvas::Stage,
    shape_canvas::{Spot, show_handle, snap_point},
};
use crate::widgets::clicks::Clicks as _;
use crate::widgets::hand::hand_modifiers;
use crate::{
    editor::{
        EditorAction, EditorCommand, shape_edit::commands_for_shape_knobs, style_edit::EditMoment,
    },
    model::{
        keyframe::Whisker,
        mask::{ContourPoint, MaskVector},
        project::Clip,
        shape::{PenPath, ShapeKnob},
    },
    state::{
        UiState,
        canvas::{ProjectPoint, ShapeGrip, ShapeHold},
        last_choice::{LastChoice, Placed},
    },
};
use egui::{CursorIcon, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use property::KnobValue;

/// На столько частей делят сторону, пока ищут место под рукой.
const SIDE_STEPS: u8 = 32;
const HINT: &str = "Drag: move · Double click: corner or curve · Alt+click: remove";
const LINE_HINT: &str = "Double click: add a point";

pub(super) fn show(
    ui: &mut Ui,
    stage: &Stage<'_>,
    path: &PenPath,
    state: &mut UiState,
) -> Vec<EditorAction> {
    let shown = stage.clip.shown_style_at(stage.at, stage.sights);
    let screen = |place: MaskVector| on_screen(stage, shown.on_frame(place));
    let mut actions = Vec::new();
    let points = path.points();
    add_point(ui, stage, path, &screen, state, &mut actions);
    for (index, point) in points.iter().enumerate() {
        let center = screen(point.position);
        // Усы видны только у выбранной точки: иначе кадр утонул бы в ручках.
        let own = LastChoice::Knot {
            clip: stage.clip.id(),
            index,
        };
        let is_chosen = state.last_choice() == own;
        for whisker in Whisker::BOTH.into_iter().filter(|_| is_chosen) {
            let reach = *whisker_of(point, whisker);
            if reach == MaskVector::ZERO {
                continue;
            }
            let end = screen(point.position.plus(reach));
            let theme = &stage.config.theme;
            let line = [center, end];
            stage
                .painter
                .line_segment(line, Stroke::new(3.0, theme.overlay_bg));
            stage
                .painter
                .line_segment(line, Stroke::new(1.0, theme.accent));
            let hold = ShapeHold::KnotWhisker(index, whisker);
            if show_handle(ui, stage, Spot::exact(end), hold, state, &mut actions) {
                drag(ui, stage, state, &mut actions);
            }
        }
    }
    for (index, point) in points.iter().enumerate() {
        let center = screen(point.position);
        let hold = ShapeHold::Knot(index);
        if show_handle(ui, stage, Spot::exact(center), hold, state, &mut actions) {
            drag(ui, stage, state, &mut actions);
        }
        // Щелчки ловит то, что лежит сверху: под ручкой, которую только тянут, их не слышно. К тому же ручка сперва кончает жест,
        // открытый нажатием, и правка щелчка ложится уже сама по себе.
        let Some(click) = point_clicks(ui, stage, center, index) else {
            continue;
        };
        state.hold_knot(stage.clip.id(), index);
        let changed = match click {
            PointClick::Choose => None,
            PointClick::Remove => path.without_point(index),
            PointClick::Toggle => path.with_changed_point(index, toggled(path, index, stage)),
        };
        let command = changed.and_then(|path| command(stage, stage.clip, &path));
        actions.extend(command.map(EditorAction::Command));
    }
    actions
}

enum PointClick {
    /// Точку взяли: дальше Delete о ней.
    Choose,
    Remove,
    Toggle,
}

/// Щелчки по точке. Протяжку ведёт её ручка.
fn point_clicks(ui: &Ui, stage: &Stage<'_>, center: Pos2, index: usize) -> Option<PointClick> {
    let id = ui.make_persistent_id(("path-point-clicks", stage.clip.id().value(), index));
    let place = Rect::from_center_size(center, Vec2::splat(HANDLE_SIZE));
    let response = ui.interact(place, id, Sense::click());
    let response = response.on_hover_text(HINT);
    if response.was_double_clicked() {
        return Some(PointClick::Toggle);
    }
    let is_alt = ui.input(hand_modifiers).alt;
    if response.clicked() && is_alt {
        return Some(PointClick::Remove);
    }
    // Нажатие считается, только если досталось самой точке: окно поверх кадра забирает его себе. Быстрый щелчок умещается в один кадр.
    let is_taken =
        response.is_pointer_button_down_on() && ui.input(|input| input.pointer.primary_pressed());
    (is_taken || response.clicked()).then_some(PointClick::Choose)
}

/// Двойной щелчок по самой линии ставит на неё точку.
fn add_point(
    ui: &Ui,
    stage: &Stage<'_>,
    path: &PenPath,
    screen: &impl Fn(MaskVector) -> Pos2,
    state: &mut UiState,
    actions: &mut Vec<EditorAction>,
) {
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let Some(pointer) = pointer.filter(|_| state.canvas.shape_grip().is_none()) else {
        return;
    };
    let Some((away, side, share, place)) = nearest(path, is_closed(stage), pointer, screen) else {
        return;
    };
    if away > HANDLE_SIZE * 0.5 {
        return;
    }
    let id = ui.make_persistent_id(("path-line", stage.clip.id().value()));
    let place = Rect::from_center_size(place, Vec2::splat(HANDLE_SIZE));
    let response = ui.interact(place, id, Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    }
    if response.on_hover_text(LINE_HINT).was_double_clicked()
        && let Some(path) = path.with_point_on_side(side, share)
        && let Some(command) = command(stage, stage.clip, &path)
    {
        actions.push(EditorAction::Command(command));
        state.place(Placed::Knot {
            clip: stage.clip.id(),
            index: side + 1,
        });
    }
}

/// Ближайшее к руке место линии: расстояние, сторона, доля пути по ней и точка экрана.
fn nearest(
    path: &PenPath,
    is_closed: bool,
    pointer: Pos2,
    screen: &impl Fn(MaskVector) -> Pos2,
) -> Option<(f32, usize, f32, Pos2)> {
    let points = path.points();
    let sides = points.len() - usize::from(!is_closed);
    let places = (0..sides).flat_map(|side| {
        // Края стороны — сами точки: новой там не место.
        (1..SIDE_STEPS).map(move |step| (side, f32::from(step) / f32::from(SIDE_STEPS)))
    });
    let measured = places.map(|(side, share)| {
        let next = &points[(side + 1) % points.len()];
        let place = screen(points[side].place_toward(next, share));
        (place.distance(pointer), side, share, place)
    });
    measured.min_by(|one, other| one.0.total_cmp(&other.0))
}

fn is_closed(stage: &Stage<'_>) -> bool {
    let local = stage.clip.local_time(stage.at);
    let shape = stage.clip.shape();
    let closed = shape.and_then(|shape| shape.value_at(ShapeKnob::Closed.id(), local));
    closed == Some(KnobValue::Flag(true))
}

/// Угол становится плавной точкой, а плавная — углом.
fn toggled(path: &PenPath, index: usize, stage: &Stage<'_>) -> ContourPoint {
    let points = path.points();
    let point = points[index];
    if !point.is_corner() {
        return ContourPoint::corner(point.position);
    }
    let count = points.len();
    let (before, after) = if is_closed(stage) {
        ((index + count - 1) % count, (index + 1) % count)
    } else {
        (index.saturating_sub(1), (index + 1).min(count - 1))
    };
    // Шестая часть: столько даёт сглаженная кривая через три точки.
    let along = points[after].position.minus(points[before].position);
    let reach = along.times(1.0 / 6.0);
    ContourPoint {
        position: point.position,
        handle_in: reach.times(-1.0),
        handle_out: reach,
    }
}

const fn whisker_of(point: &ContourPoint, whisker: Whisker) -> &MaskVector {
    match whisker {
        Whisker::Arriving => &point.handle_in,
        Whisker::Leaving => &point.handle_out,
    }
}

/// Точка с новым усом. Второй смотрит в обратную сторону своей длиной, а `is_apart` его не трогает.
pub(super) fn bent(
    mut point: ContourPoint,
    whisker: Whisker,
    reach: MaskVector,
    is_apart: bool,
) -> ContourPoint {
    let (own, other) = match whisker {
        Whisker::Arriving => (&mut point.handle_in, &mut point.handle_out),
        Whisker::Leaving => (&mut point.handle_out, &mut point.handle_in),
    };
    *own = reach;
    let length = reach.length();
    if !is_apart && length > 0.0 {
        *other = reach.times(-other.length() / length);
    }
    point
}

fn drag(ui: &Ui, stage: &Stage<'_>, state: &UiState, actions: &mut Vec<EditorAction>) {
    let Some(ShapeGrip { clip, hold, offset }) = state.canvas.shape_grip() else {
        return;
    };
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let local = clip.local_time(stage.at);
    let path = clip.shape().and_then(|shape| shape.path_at(local));
    let (Some(pointer), Some(path)) = (pointer, path) else {
        return;
    };
    let ProjectPoint { x, y } = stage.viewport.viewport_to_project(pointer);
    let hand = MaskVector::new(x, y).plus(*offset);
    let shown = clip.shown_style_at(stage.at, stage.sights);
    let is_alt = ui.input(|input| input.modifiers.alt);
    let changed = match hold {
        ShapeHold::Knot(index) => path.points().get(*index).and_then(|point| {
            let hand = hand.plus(snap_point(ui, stage, state, hand, [true, true]));
            let position = shown.untouched(hand);
            path.with_changed_point(*index, ContourPoint { position, ..*point })
        }),
        ShapeHold::KnotWhisker(index, whisker) => path.points().get(*index).and_then(|point| {
            let reach = shown.untouched(hand).minus(point.position);
            path.with_changed_point(*index, bent(*point, *whisker, reach, is_alt))
        }),
        _ => return,
    };
    let command = changed.and_then(|changed| command(stage, clip, &changed));
    actions.push(command.map_or(EditorAction::PreviewNothing, EditorAction::Preview));
}

/// Путь с ключами меняется ключом на курсоре, без ключей — целиком. `None` — путь такой и есть.
fn command(stage: &Stage<'_>, clip: &Clip, path: &PenPath) -> Option<EditorCommand> {
    let moment = EditMoment::new(stage.document, stage.at);
    let form = [(ShapeKnob::Form.id(), KnobValue::Form(path.form()))];
    commands_for_shape_knobs(clip, &form, moment).pop()
}
