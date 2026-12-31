//! Ручки фигуры в кадре: рамка меняет её ширину и высоту, точки в углах — скругление, кончик
//! хвоста ведёт выноску.
//!
//! Рамка не увеличивает клип, как у видео, а меняет саму фигуру: углы и обводка остаются прежними.
use super::{
    canvas::{HANDLE_SIZE, overlay_name},
    course::frame_around,
    guides::{self, Guides},
    line_canvas,
    path_canvas::Stage,
    pen_canvas,
};
use crate::theme::shape::SMALL_RADIUS;
use crate::{
    editor::{
        EditorAction, EditorCommand, shape_edit::commands_for_shape_knobs, style_edit::EditMoment,
    },
    engine::{shape_area, text_area},
    model::{
        clip_style::ClipStyle,
        keyframe::{KeyframeParameter, Whisker},
        mask::MaskVector,
        project::{Clip, LaidArea},
        shape::{LineEnd, Shape, ShapeBuild, ShapeKind, ShapeKnob},
    },
    state::{
        UiState,
        canvas::{ProjectPoint, ShapeGrip, ShapeHold, TextEdge},
        last_choice::LastChoice,
    },
};
use egui::{CursorIcon, FontId, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};
use projection::Projection;
use property::{Id, KnobValue};

/// Фигура не исчезает под рукой: меньше точки она не станет.
const LEAST_SIDE: f32 = 1.0;
/// Точка скругления не заходит на угол рамки: отступ от него, точек экрана.
const CORNER_INSET: f32 = 16.0;
const CORNER_RADIUS: f32 = 4.0;
/// Кегль подписи отступа.
const PADDING_LABEL: f32 = 10.0;
const KNOT_RADIUS: f32 = 3.5;
/// У мелкой на экране фигуры остаются только углы рамки: остальные ручки лежали бы друг на друге.
const ROOM_FOR_SIDES: f32 = 40.0;
const ROOM_FOR_CORNERS: f32 = 64.0;
/// Ближе этой доли половины стороны рука к точке вращения размера уже не меряет.
const MEASURABLE_ARM: f32 = 0.05;

const SIDES: [(i8, i8); 8] = [
    (-1, -1),
    (1, -1),
    (1, 1),
    (-1, 1),
    (0, -1),
    (1, 0),
    (0, 1),
    (-1, 0),
];

/// Показывает ручки и отдаёт правки. Во время показа их нет: они закрывали бы картинку.
pub(super) fn show(ui: &mut Ui, stage: &Stage<'_>, state: &mut UiState) -> Vec<EditorAction> {
    let clip = stage.clip;
    let (Some(shape), Some(area)) = (clip.shape(), shape_area(clip, stage.at, stage.sights)) else {
        return Vec::new();
    };
    if state.player.is_playing() {
        return Vec::new();
    }
    if shape.kind().build() == ShapeBuild::Line {
        return line_canvas::show(ui, stage, shape, state);
    }
    let shown = clip.shown_style_at(stage.at, stage.sights);
    let screen = |place: MaskVector| {
        let place = shown.on_frame(place);
        let (x, y) = (place.x, place.y);
        stage.viewport.project_to_viewport(ProjectPoint { x, y })
    };
    let corners = area.corners().map(screen);
    let room = Vec2::new(
        corners[0].distance(corners[1]),
        corners[0].distance(corners[3]),
    );
    label_padding(stage, area, screen);
    let mut actions = Vec::new();
    let mut handle = |ui: &mut Ui, spot: Spot, hold: ShapeHold, state: &mut UiState| {
        let is_held = show_handle(ui, stage, spot, hold, state, &mut actions);
        if is_held {
            drag(ui, stage, state, &mut actions);
        }
    };
    if let Some(tail) = tail_of(shape, stage) {
        let spot = Spot::exact(screen(area.center.plus(tail)));
        handle(ui, spot, ShapeHold::Tail, state);
    }
    if room.min_elem() >= ROOM_FOR_CORNERS {
        let radii = radii_of(shape, stage);
        for (index, radius) in radii.into_iter().flatten().enumerate() {
            let grown = MaskVector::new(shown.scale_x(), shown.scale_y()).times(0.01);
            let points = room.x / (area.size.x * grown.x).max(f32::MIN_POSITIVE);
            let place = corner_place(
                area,
                index,
                radius,
                |axis| CORNER_INSET / (points * axis).max(f32::MIN_POSITIVE),
                grown,
            );
            handle(
                ui,
                Spot::exact(screen(place)),
                ShapeHold::Corner(index),
                state,
            );
        }
    }
    // Середины сторон у пути легли бы среди его точек: ему хватает углов.
    let has_sides = shape.kind().build() != ShapeBuild::Path;
    let framed = frame_around(clip, area, &shown, stage.viewport);
    for (horizontal, vertical) in SIDES {
        let hold = ShapeHold::Side {
            horizontal,
            vertical,
        };
        // Середина стороны прячется, когда сторона коротка.
        let is_shown = match (horizontal, vertical) {
            (0, _) => has_sides && room.x >= ROOM_FOR_SIDES,
            (_, 0) => has_sides && room.y >= ROOM_FOR_SIDES,
            _ => true,
        };
        if is_shown {
            let side = (horizontal, vertical);
            let spot = Spot {
                shown: screen(edge_of(framed, side)),
                leads: screen(edge_of(area, side)),
            };
            handle(ui, spot, hold, state);
        }
    }
    // Точки пути лежат поверх рамки: крайние стоят прямо на ней.
    if let Some(path) = shape.path_at(clip.local_time(stage.at)) {
        actions.extend(pen_canvas::show(ui, stage, &path, state));
    }
    actions
}

/// Место ручки на экране.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    /// Где её видно.
    shown: Pos2,
    /// Какую точку фигуры она ведёт.
    leads: Pos2,
}

impl Spot {
    /// Ручка стоит прямо на том, что ведёт.
    pub(super) const fn exact(at: Pos2) -> Self {
        Self {
            shown: at,
            leads: at,
        }
    }
}

/// Рисует ручку и начинает протяжку. Отвечает, тянут ли сейчас именно её.
pub(super) fn show_handle(
    ui: &mut Ui,
    stage: &Stage<'_>,
    spot: Spot,
    hold: ShapeHold,
    state: &mut UiState,
    actions: &mut Vec<EditorAction>,
) -> bool {
    let at = spot.shown;
    let id = ui.make_persistent_id(("shape-handle", stage.clip.id().value(), hold));
    let place = Rect::from_center_size(at, Vec2::splat(HANDLE_SIZE));
    let response = ui.interact(place, id, Sense::drag());
    overlay_name(&response, name_of(hold));
    let is_active = response.hovered() || response.dragged();
    let theme = &stage.config.theme;
    let ink = if is_active {
        theme.accent
    } else {
        theme.overlay_text
    };
    match hold {
        ShapeHold::Side { .. } | ShapeHold::TextEdge(_) => {
            let side = if is_corner(hold) { 9.0 } else { 7.0 };
            let place = Rect::from_center_size(at, Vec2::splat(side));
            stage
                .painter
                .rect_filled(place.expand(1.0), 2.0, theme.overlay_bg);
            stage.painter.rect_filled(place, 2.0, ink);
        }
        // Залитая ручка закрыла бы остриё стрелки.
        ShapeHold::End(_) => {
            let place = Rect::from_center_size(at, Vec2::splat(11.0));
            for (width, ink) in [(4.0, theme.overlay_bg), (2.0, ink)] {
                let stroke = Stroke::new(width, ink);
                stage
                    .painter
                    .rect_stroke(place, 2.0, stroke, StrokeKind::Middle);
            }
        }
        ShapeHold::Knot(index) => {
            let own = LastChoice::Knot {
                clip: stage.clip.id(),
                index,
            };
            // Выбранная — наоборот: светлая в цветном кольце. Усов у угловой точки нет, и по ним её не узнать.
            let (ring, ink) = if state.last_choice() == own {
                state.see(own);
                (theme.accent, theme.overlay_text)
            } else if is_active {
                (theme.overlay_text, theme.overlay_bg)
            } else {
                (theme.overlay_text, theme.accent)
            };
            let painter = stage.painter;
            painter.circle_filled(at, KNOT_RADIUS + 1.5, ring);
            painter.circle_filled(at, KNOT_RADIUS, ink);
        }
        ShapeHold::Corner(_) | ShapeHold::Tail | ShapeHold::Bend | ShapeHold::KnotWhisker(..) => {
            let back = Stroke::new(3.0, theme.overlay_bg);
            stage.painter.circle_stroke(at, CORNER_RADIUS, back);
            stage
                .painter
                .circle_stroke(at, CORNER_RADIUS, Stroke::new(1.5, ink));
        }
    }
    if is_active {
        ui.ctx().set_cursor_icon(cursor_of(hold));
    }
    if response.drag_started_by(PointerButton::Primary)
        && let Some(press) = ui.input(|input| input.pointer.press_origin())
    {
        let place = |pointer| {
            let ProjectPoint { x, y } = stage.viewport.viewport_to_project(pointer);
            MaskVector::new(x, y)
        };
        state.canvas.hold_shape(ShapeGrip {
            clip: Box::new(stage.clip.clone()),
            hold,
            offset: place(spot.leads).minus(place(press)),
        });
        actions.push(EditorAction::BeginGesture);
    }
    let is_held = state.canvas.shape_grip().is_some_and(|it| it.hold == hold);
    if response.drag_stopped() && is_held {
        state.canvas.release_shape();
        actions.push(EditorAction::CommitGesture);
        return false;
    }
    if is_held && response.dragged() && !guides::has_moved(ui) {
        actions.push(EditorAction::PreviewNothing);
        return false;
    }
    is_held && response.dragged()
}

/// Кадр протяжки: фигура, какой она была при нажатии, плюс то, где рука сейчас.
fn drag(ui: &Ui, stage: &Stage<'_>, state: &UiState, actions: &mut Vec<EditorAction>) {
    let Some(ShapeGrip { clip, hold, offset }) = state.canvas.shape_grip() else {
        return;
    };
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let (Some(pointer), Some(shape), Some(area)) = (
        pointer,
        clip.shape(),
        shape_area(clip, stage.at, stage.sights),
    ) else {
        return;
    };
    let modifiers = ui.input(|input| input.modifiers);
    let ProjectPoint { x, y } = stage.viewport.viewport_to_project(pointer);
    let mut hand = MaskVector::new(x, y).plus(*offset);
    let shown = clip.shown_style_at(stage.at, stage.sights);
    if let ShapeHold::Side {
        horizontal,
        vertical,
    } = hold
    {
        let follows = [*horizontal != 0, *vertical != 0];
        hand = hand.plus(snap(ui, stage, state, &shown, hand, follows));
    }
    let local = shown.untouched(hand);
    let moment = EditMoment::new(stage.document, stage.at);
    let commands = match hold {
        ShapeHold::Side {
            horizontal,
            vertical,
        } => {
            let pull = Pull {
                side: (*horizontal, *vertical),
                hand: local,
                is_even: modifiers.shift,
                from_middle: modifiers.alt,
            };
            match text_area(clip, stage.at, stage.sights) {
                Some(text) => pad(clip, text, &pull, moment),
                None => resize(clip, area, &pull, moment),
            }
        }
        ShapeHold::Corner(index) => {
            let radius = radius_under(area, *index, local);
            let values = rounded(shape, stage, *index, radius, modifiers.alt);
            commands_for_shape_knobs(clip, &values, moment)
        }
        ShapeHold::Tail => {
            let tail = local.minus(area.center);
            let tail = KnobValue::Vector2([tail.x.round(), tail.y.round()]);
            commands_for_shape_knobs(clip, &[(ShapeKnob::Tail.id(), tail)], moment)
        }
        // Концы и точки ведут свои модули.
        ShapeHold::End(_)
        | ShapeHold::Bend
        | ShapeHold::Knot(_)
        | ShapeHold::KnotWhisker(..)
        | ShapeHold::TextEdge(_) => {
            return;
        }
    };
    actions.push(match commands.len() {
        0 => EditorAction::PreviewNothing,
        _ => EditorAction::Preview(EditorCommand::Group(commands)),
    });
}

/// Насколько подвинуть руку к направляющей. Повёрнутая и наклонённая рамка ни к чему не липнет: её
/// стороны не идут вдоль кадра.
fn snap(
    ui: &Ui,
    stage: &Stage<'_>,
    state: &UiState,
    shown: &ClipStyle,
    hand: MaskVector,
    follows: [bool; 2],
) -> MaskVector {
    if shown.rotation % 360.0 != 0.0 {
        return MaskVector::ZERO;
    }
    snap_point(ui, stage, state, hand, follows)
}

/// То же для одной точки: поворот клипа ей не мешает.
pub(super) fn snap_point(
    ui: &Ui,
    stage: &Stage<'_>,
    state: &UiState,
    hand: MaskVector,
    follows: [bool; 2],
) -> MaskVector {
    if stage.clip.laid_at(stage.at, stage.sights) != Projection::STILL {
        return MaskVector::ZERO;
    }
    let settings = guides::settings_for_grab(ui, state);
    let own = Some(stage.clip.id());
    let guides = Guides::collect(stage.document, own, stage.at, stage.viewport, settings);
    let found = guides.map(|guides| guides.point(hand, follows));
    let found = found.unwrap_or_default();
    guides::paint(stage.painter, stage.viewport, &found.lines, stage.config);
    found.by
}

/// Рука на стороне или углу рамки.
struct Pull {
    /// Какие края едут за рукой: −1, 0 или 1 по каждой оси.
    side: (i8, i8),
    /// Где рука, в точках самого клипа.
    hand: MaskVector,
    /// Стороны растут вместе.
    is_even: bool,
    /// Противоположный край едет навстречу.
    from_middle: bool,
}

/// Одна ось рамки: середина и длина.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Extent {
    middle: f32,
    length: f32,
}

impl Extent {
    /// Длина, при которой край `side` окажется под рукой.
    fn length_under(self, side: i8, hand: f32, from_middle: bool) -> f32 {
        let away = (hand - self.middle) * f32::from(side);
        let length = if from_middle {
            away * 2.0
        } else {
            away + self.length / 2.0
        };
        length.max(LEAST_SIDE)
    }

    /// Та же ось с новой длиной: стоит середина или противоположный край.
    fn with_length(self, length: f32, side: i8, from_middle: bool) -> Self {
        let grown = if from_middle {
            0.0
        } else {
            (length - self.length) / 2.0 * f32::from(side)
        };
        Self {
            middle: self.middle + grown,
            length,
        }
    }

    /// Длина стороны, у которой есть ключи: она растёт от точки вращения, и край под рукой делит
    /// путь до неё в той же доле.
    fn length_from(self, pivot: f32, side: i8, hand: f32) -> f32 {
        let edge = self.middle + self.length / 2.0 * f32::from(side);
        let arm = edge - pivot;
        if arm.abs() < self.length * MEASURABLE_ARM {
            return self.length;
        }
        (self.length * (hand - pivot) / arm).max(LEAST_SIDE)
    }
}

/// Новая рамка: сначала длины сторон, потом то, куда от этого ушла середина.
fn pulled(area: LaidArea, pull: &Pull) -> LaidArea {
    let axes = [
        (area.center.x, area.size.x, pull.side.0, pull.hand.x),
        (area.center.y, area.size.y, pull.side.1, pull.hand.y),
    ];
    let extents = axes.map(|(middle, length, _, _)| Extent { middle, length });
    let mut lengths = [0, 1].map(|axis| {
        let (_, length, side, hand) = axes[axis];
        if side == 0 {
            length
        } else {
            extents[axis].length_under(side, hand, pull.from_middle)
        }
    });
    if pull.is_even {
        // Обе стороны растут во столько раз, во сколько просит та, что ушла дальше.
        let ratio = |axis: usize| lengths[axis] / extents[axis].length.max(LEAST_SIDE);
        let ratio = match pull.side {
            (0, _) => ratio(1),
            (_, 0) => ratio(0),
            _ => ratio(0).max(ratio(1)),
        };
        lengths = [0, 1].map(|axis| (extents[axis].length * ratio).max(LEAST_SIDE));
    }
    let [across, down] = [0, 1].map(|axis| {
        let length = lengths[axis].round().max(LEAST_SIDE);
        extents[axis].with_length(length, axes[axis].2, pull.from_middle)
    });
    LaidArea {
        center: MaskVector::new(across.middle, down.middle),
        size: MaskVector::new(across.length, down.length),
    }
}

/// Плашка облегает текст, и её край ведёт отступ: с обеих сторон сразу, иначе текст встал бы криво.
fn pad(clip: &Clip, text: LaidArea, pull: &Pull, moment: EditMoment) -> Vec<EditorCommand> {
    let own = clip.padding_at(moment.at());
    let away = pull.hand.minus(text.center);
    let reach = |side: i8, away: f32, length: f32, own: f32| match side {
        0 => own,
        side => (f32::from(side) * away - length / 2.0).round().max(0.0),
    };
    let mut padding = [
        reach(pull.side.0, away.x, text.size.x, own.x),
        reach(pull.side.1, away.y, text.size.y, own.y),
    ];
    if pull.is_even {
        let widest = match pull.side {
            (_, 0) => padding[0],
            (0, _) => padding[1],
            _ => padding[0].max(padding[1]),
        };
        padding = [widest; 2];
    }
    let padding = (ShapeKnob::Padding.id(), KnobValue::Vector2(padding));
    commands_for_shape_knobs(clip, &[padding], moment)
}

/// Подписывает отступы плашки: сбоку от текста и под ним. Там, где числу нет места, его не видно.
fn label_padding(stage: &Stage<'_>, area: LaidArea, screen: impl Fn(MaskVector) -> Pos2) {
    let Some(text) = text_area(stage.clip, stage.at, stage.sights) else {
        return;
    };
    /// Какую долю половины стороны отступить от её середины.
    const ASIDE: f32 = 0.5;
    let padding = area.size.minus(text.size).times(0.5);
    let half = text.size.times(0.5);
    let spots = [
        // Ниже и левее середин сторон: там стоят ручки рамки.
        (
            padding.x,
            MaskVector::new(half.x, half.y * ASIDE),
            MaskVector::new(half.x + padding.x, half.y * ASIDE),
        ),
        (
            padding.y,
            MaskVector::new(-half.x * ASIDE, half.y),
            MaskVector::new(-half.x * ASIDE, half.y + padding.y),
        ),
    ];
    for (length, from, to) in spots {
        let [from, to] = [from, to].map(|place| screen(area.center.plus(place)));
        let color = stage.config.theme.overlay_text;
        let label = stage.painter.layout_no_wrap(
            format!("{length:.0}"),
            FontId::proportional(PADDING_LABEL),
            color,
        );
        if from.distance(to) < label.size().min_elem() {
            continue;
        }
        stage
            .painter
            .line_segment([from, to], Stroke::new(1.0, color));
        let place = Rect::from_center_size(from.lerp(to, 0.5), label.size());
        stage
            .painter
            .rect_filled(place, SMALL_RADIUS, stage.config.theme.overlay_bg);
        stage.painter.galley(place.min, label, color);
    }
}

/// Команды новой рамки. Сторона с ключами получает ключ на курсоре, остальное — постоянную рамку.
fn resize(clip: &Clip, area: LaidArea, pull: &Pull, moment: EditMoment) -> Vec<EditorCommand> {
    let wanted = pulled(area, pull);
    let pivot = clip.style().pivot;
    let axes = [
        (
            ShapeKnob::Width,
            area.center.x,
            area.size.x,
            pivot.x,
            pull.side.0,
            pull.hand.x,
        ),
        (
            ShapeKnob::Height,
            area.center.y,
            area.size.y,
            pivot.y,
            pull.side.1,
            pull.hand.y,
        ),
    ];
    let mut commands = vec![EditorCommand::FrameClipShape {
        clip: clip.id(),
        area: wanted,
        at: moment.at(),
    }];
    let mut keyed: Vec<(Id, KnobValue)> = Vec::new();
    for (knob, middle, length, pivot, side, hand) in axes {
        let is_keyed = clip.moves(KeyframeParameter::Shape(knob.id()));
        if is_keyed && side != 0 {
            let length = Extent { middle, length }.length_from(pivot, side, hand);
            keyed.push((knob.id(), length.round().into()));
        }
    }
    commands.extend(commands_for_shape_knobs(clip, &keyed, moment));
    commands
}

/// Скругления углов по часовой стрелке. `None` — у этой фигуры их в кадре не правят.
fn radii_of(shape: &Shape, stage: &Stage<'_>) -> Option<[f32; 4]> {
    let at = stage.clip.local_time(stage.at);
    let number = |knob: ShapeKnob| shape.value_at(knob.id(), at)?.number();
    match shape.kind_at(at) {
        ShapeKind::Rectangle => match has_own_corners(shape, stage) {
            true => match shape.value_at(ShapeKnob::CornerRadii.id(), at)? {
                KnobValue::Vector4(radii) => Some(radii),
                _ => None,
            },
            false => Some([number(ShapeKnob::Corners)?; 4]),
        },
        ShapeKind::Callout => Some([number(ShapeKnob::Corners)?; 4]),
        ShapeKind::Ellipse
        | ShapeKind::Polygon
        | ShapeKind::Star
        | ShapeKind::Line
        | ShapeKind::Arrow
        | ShapeKind::Path
        | ShapeKind::Drawing => None,
    }
}

fn has_own_corners(shape: &Shape, stage: &Stage<'_>) -> bool {
    let at = stage.clip.local_time(stage.at);
    shape.value_at(ShapeKnob::EachCorner.id(), at) == Some(KnobValue::Flag(true))
}

/// Новые скругления: рука ведёт все углы, а с Alt — только свой.
fn rounded(
    shape: &Shape,
    stage: &Stage<'_>,
    index: usize,
    radius: f32,
    only_this: bool,
) -> Vec<(Id, KnobValue)> {
    let has_own = has_own_corners(shape, stage);
    let at = stage.clip.local_time(stage.at);
    let is_split = only_this && shape.kind_at(at) == ShapeKind::Rectangle;
    if !is_split && !has_own {
        return vec![(ShapeKnob::Corners.id(), radius.into())];
    }
    let mut radii = [radius; 4];
    if is_split {
        radii = radii_of(shape, stage).unwrap_or(radii);
        radii[index] = radius;
    }
    let radii = (ShapeKnob::CornerRadii.id(), KnobValue::Vector4(radii));
    let own = (ShapeKnob::EachCorner.id(), KnobValue::Flag(true));
    vec![own, radii]
}

fn tail_of(shape: &Shape, stage: &Stage<'_>) -> Option<MaskVector> {
    let at = stage.clip.local_time(stage.at);
    if shape.kind_at(at) != ShapeKind::Callout {
        return None;
    }
    let tail = shape.value_at(ShapeKnob::Tail.id(), at)?;
    match tail.vector() {
        Some(&[x, y]) => Some(MaskVector::new(x, y)),
        _ => None,
    }
}

/// Куда от угла смотрит середина фигуры.
const fn inward(index: usize) -> (f32, f32) {
    match index {
        0 => (1.0, 1.0),
        1 => (-1.0, 1.0),
        2 => (-1.0, -1.0),
        _ => (1.0, -1.0),
    }
}

/// Где стоит точка скругления: в середине дуги угла, но не ближе отступа к самому углу.
fn corner_place(
    area: LaidArea,
    index: usize,
    radius: f32,
    inset: impl Fn(f32) -> f32,
    grown: MaskVector,
) -> MaskVector {
    let corner = area.corners()[index];
    let (across, down) = inward(index);
    let most = area.size.x.min(area.size.y) / 2.0;
    let radius = radius.min(most);
    let reach = |grown: f32, side: f32| radius.max(inset(grown)).min(side / 2.0);
    corner.plus(MaskVector::new(
        across * reach(grown.x, area.size.x),
        down * reach(grown.y, area.size.y),
    ))
}

/// Какое скругление просит рука у угла `index`.
fn radius_under(area: LaidArea, index: usize, hand: MaskVector) -> f32 {
    let (across, down) = inward(index);
    let away = hand.minus(area.corners()[index]);
    let most = area.size.x.min(area.size.y) / 2.0;
    let reach = f32::midpoint(away.x * across, away.y * down);
    reach.round().clamp(0.0, most)
}

/// Точка рамки: угол или середина стороны.
fn edge_of(area: LaidArea, (horizontal, vertical): (i8, i8)) -> MaskVector {
    area.center.plus(MaskVector::new(
        area.size.x / 2.0 * f32::from(horizontal),
        area.size.y / 2.0 * f32::from(vertical),
    ))
}

const fn is_corner(hold: ShapeHold) -> bool {
    matches!(hold, ShapeHold::Side { horizontal, vertical } if horizontal != 0 && vertical != 0)
}

const fn cursor_of(hold: ShapeHold) -> CursorIcon {
    match hold {
        ShapeHold::Side { vertical: 0, .. } | ShapeHold::TextEdge(_) => {
            CursorIcon::ResizeHorizontal
        }
        ShapeHold::Side { horizontal: 0, .. } => CursorIcon::ResizeVertical,
        ShapeHold::Side {
            horizontal,
            vertical,
        } if horizontal == vertical => CursorIcon::ResizeNwSe,
        ShapeHold::Side { .. } => CursorIcon::ResizeNeSw,
        ShapeHold::Corner(_)
        | ShapeHold::Tail
        | ShapeHold::End(_)
        | ShapeHold::Bend
        | ShapeHold::Knot(_)
        | ShapeHold::KnotWhisker(..) => CursorIcon::Grab,
    }
}

/// Имя ручки для чтения с экрана и для тестов.
const fn name_of(hold: ShapeHold) -> &'static str {
    match hold {
        ShapeHold::Side {
            horizontal,
            vertical,
        } => match (horizontal, vertical) {
            (-1, -1) => "Shape: top left",
            (0, -1) => "Shape: top",
            (1, -1) => "Shape: top right",
            (1, 0) => "Shape: right",
            (1, 1) => "Shape: bottom right",
            (0, 1) => "Shape: bottom",
            (-1, 1) => "Shape: bottom left",
            _ => "Shape: left",
        },
        ShapeHold::TextEdge(TextEdge::Left) => "Text: left edge",
        ShapeHold::TextEdge(TextEdge::Right) => "Text: right edge",
        ShapeHold::Corner(index) => match index {
            0 => "Round the top left corner",
            1 => "Round the top right corner",
            2 => "Round the bottom right corner",
            _ => "Round the bottom left corner",
        },
        ShapeHold::Tail => "Callout tail",
        ShapeHold::End(LineEnd::Start) => "Line start",
        ShapeHold::End(LineEnd::Finish) => "Line end",
        ShapeHold::Bend => "Bend the line",
        ShapeHold::Knot(_) => "Path point",
        ShapeHold::KnotWhisker(_, Whisker::Arriving) => "Bend before the point",
        ShapeHold::KnotWhisker(_, Whisker::Leaving) => "Bend after the point",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> LaidArea {
        LaidArea {
            center: MaskVector::new(10.0, 0.0),
            size: MaskVector::new(200.0, 100.0),
        }
    }

    fn pull(side: (i8, i8), hand: (f32, f32)) -> Pull {
        Pull {
            side,
            hand: MaskVector::new(hand.0, hand.1),
            is_even: false,
            from_middle: false,
        }
    }

    fn laid(center: (f32, f32), size: (f32, f32)) -> LaidArea {
        LaidArea {
            center: MaskVector::new(center.0, center.1),
            size: MaskVector::new(size.0, size.1),
        }
    }

    #[test]
    fn a_pulled_side_leaves_the_other_one_alone() {
        let right = pulled(area(), &pull((1, 0), (160.0, 999.0)));
        assert_eq!(
            right,
            laid((35.0, 0.0), (250.0, 100.0)),
            "левый край на −90"
        );
        let corner = pulled(area(), &pull((-1, -1), (-140.0, -70.0)));
        assert_eq!(corner, laid((-15.0, -10.0), (250.0, 120.0)));
        let inside_out = pulled(area(), &pull((1, 0), (-500.0, 0.0)));
        assert_eq!(inside_out.size.x, LEAST_SIDE, "рамка не выворачивается");
    }

    #[test]
    fn shift_keeps_the_proportions_and_alt_keeps_the_middle() {
        let even = Pull {
            is_even: true,
            ..pull((1, 1), (210.0, 50.0))
        };
        assert_eq!(pulled(area(), &even), laid((60.0, 25.0), (300.0, 150.0)));
        let middle = Pull {
            from_middle: true,
            ..pull((1, 0), (160.0, 0.0))
        };
        assert_eq!(pulled(area(), &middle), laid((10.0, 0.0), (300.0, 100.0)));
    }

    /// Сторона с ключами растёт от точки вращения, и край всё равно под рукой.
    #[test]
    fn a_keyed_side_grows_from_the_pivot() {
        let side = Extent {
            middle: 0.0,
            length: 100.0,
        };
        // Точка внизу: тянут верхний край с −50 до −150.
        assert_eq!(side.length_from(50.0, -1, -150.0), 200.0);
        // Точка на самом крае, который тянут: мерить нечем.
        assert_eq!(side.length_from(50.0, 1, 90.0), 100.0);
    }

    #[test]
    fn the_rounding_dot_stands_on_its_arc_and_reads_back() {
        let grown = MaskVector::new(1.0, 1.0);
        for index in 0..4 {
            let place = corner_place(area(), index, 30.0, |_| 16.0, grown);
            assert_eq!(radius_under(area(), index, place), 30.0, "{index}");
        }
        let resting = corner_place(area(), 0, 0.0, |_| 16.0, grown);
        assert_eq!(resting, MaskVector::new(-74.0, -34.0), "не на самом углу");
        assert_eq!(radius_under(area(), 0, MaskVector::new(500.0, 500.0)), 50.0);
    }
}
