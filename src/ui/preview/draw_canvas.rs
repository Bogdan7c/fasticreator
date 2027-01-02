//! Рисование фигур мышью: кнопки над кадром и сама протяжка.
//!
//! Пока ведут мышь, фигура уже настоящая: каждый кадр — это документ до нажатия и новый клип в нём.
//! Поэтому видно то же, что останется, и отменяется всё одним шагом.
use super::{
    canvas::{CROP_BUTTON_WIDTH, CanvasPlacement, ViewportTransform},
    guides::{self, Guides},
    hint,
    line_canvas::even_turn,
    pen_draft::{self, PenStage},
};
use crate::model::knowledge::KnownProject;
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    library::LibraryTab,
    model::{
        mask::MaskVector,
        project::LaidArea,
        shape::{Shape, ShapeBuild, ShapeKind},
    },
    state::{
        UiState,
        canvas::CanvasMode,
        draw_tool::{DrawStart, DrawTool, shape_clip},
        last_choice::LastChoice,
    },
    theme::shape::SMALL_RADIUS,
    widgets::shape_art,
};
use egui::{CursorIcon, PointerButton, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType};

const BUTTON: Vec2 = Vec2::new(30.0, 24.0);
const GAP: f32 = 2.0;
/// Мельче этого, в точках проекта, протяжка — ещё не фигура, а дрогнувшая рука.
const LEAST_SIDE: f32 = 2.0;
const LINE_HINT: &str = "Drag to draw · Shift: even angles · Alt: from the middle · Ctrl: snapping";
const BOX_HINT: &str = "Drag to draw · Shift: equal sides · Alt: from the middle · Ctrl: snapping";

/// Кнопки видны, только пока открыта вкладка Graphics: остальным они не нужны. Отдаёт правки, если
/// инструмент взят: тогда кадр занят им.
pub(super) fn show(
    ui: &mut Ui,
    placement: &CanvasPlacement,
    viewport: ViewportTransform,
    state: &mut UiState,
    document: &KnownProject<'_>,
    config: &AppConfig,
) -> Option<Vec<EditorAction>> {
    if !is_offered(state) {
        state.draw_tool.put_away();
        return None;
    }
    buttons(ui, placement.controls, &mut state.draw_tool, config);
    let kind = state.draw_tool.kind()?;
    let id = ui.make_persistent_id("draw-shape");
    let response = ui.interact(placement.stage, id, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Draw a shape"));
    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    }
    let painter = ui.painter().with_clip_rect(placement.stage);
    let mut actions = Vec::new();
    let modifiers = ui.input(|input| input.modifiers);
    let settings = guides::settings_in_hand(ui, state);
    let at = document.edit_point(state.player.playhead());
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let pointer = pointer.map(|pointer| {
        let place = viewport.viewport_to_project(pointer);
        MaskVector::new(place.x, place.y)
    });
    // Новая фигура сама себе направляющей не служит.
    let own = state.draw_tool.start().and_then(|_| {
        let clips = state.selection().clips();
        document
            .sole_subject(clips)
            .map(crate::model::project::Clip::id)
    });
    let snapped = pointer.map(|hand| {
        let guides = Guides::collect(document, own, at, viewport, settings);
        let found = guides.map(|guides| guides.point(hand, [true, true]));
        (hand, found.unwrap_or_default())
    });
    let is_over = response.hovered() || response.dragged();
    if let Some((_, found)) = snapped.as_ref().filter(|_| is_over) {
        guides::paint(&painter, viewport, &found.lines, config);
    }
    let hint = match kind.build() {
        ShapeBuild::Box => BOX_HINT,
        ShapeBuild::Line => LINE_HINT,
        ShapeBuild::Path => pen_draft::HINT,
    };
    hint::paint(&painter, placement.stage, hint, config);
    let Some((hand, found)) = snapped else {
        return Some(actions);
    };
    if kind.build() == ShapeBuild::Path {
        let stage = PenStage {
            painter: &painter,
            viewport,
            config,
            document,
            at,
        };
        let drawn = stage.show(ui, &response, (hand, &found), state);
        state.see(LastChoice::PenPath);
        return Some(drawn.into_iter().collect());
    }
    let hand = hand.plus(found.by);
    if response.clicked() {
        let shape = Shape::fitting(kind, viewport.frame_size());
        let spec = document.fitted_inside(shape_clip(shape, hand, at));
        actions.push(EditorAction::Command(EditorCommand::ConnectClip { spec }));
        state.draw_tool.put_away();
        return Some(actions);
    }
    if response.drag_started_by(PointerButton::Primary) {
        // Рука уже ушла с места нажатия: фигура начинается там, где нажали.
        let press = ui.input(|input| input.pointer.press_origin());
        let press = press.map_or(hand, |press| {
            let place = viewport.viewport_to_project(press);
            let place = MaskVector::new(place.x, place.y);
            let guides = Guides::collect(document, None, at, viewport, settings);
            let found = guides.map(|guides| guides.point(place, [true, true]));
            place.plus(found.unwrap_or_default().by)
        });
        state.draw_tool.begin(DrawStart { place: press, at });
        actions.push(EditorAction::BeginGesture);
    }
    let Some(start) = state.draw_tool.start() else {
        return Some(actions);
    };
    if response.dragged() {
        let way = Way::of(modifiers);
        let frame = viewport.frame_size();
        let drawn = if kind.build() == ShapeBuild::Line {
            drawn_line(start.place, hand, way)
                .map(|[from, to]| Shape::between(kind, frame, from, to).centered())
        } else {
            drawn_area(start.place, hand, way)
                .map(|area| (Shape::drawn(kind, frame, area.size), area.center))
        };
        actions.push(match drawn {
            Some((shape, middle)) => EditorAction::Preview(EditorCommand::ConnectClip {
                spec: document.fitted_inside(shape_clip(shape, middle, start.at)),
            }),
            None => EditorAction::PreviewNothing,
        });
    }
    if response.drag_stopped() {
        actions.push(EditorAction::CommitGesture);
        state.draw_tool.put_away();
    }
    Some(actions)
}

/// Как протяжка становится прямоугольником.
#[derive(Debug, Clone, Copy, Default)]
struct Way {
    /// Стороны равны.
    even: bool,
    /// Нажали не в угол, а в середину.
    from_middle: bool,
}

impl Way {
    const fn of(modifiers: egui::Modifiers) -> Self {
        Self {
            even: modifiers.shift,
            from_middle: modifiers.alt,
        }
    }
}

/// `None` — рука ещё почти на месте.
fn drawn_area(start: MaskVector, hand: MaskVector, way: Way) -> Option<LaidArea> {
    let mut reach = hand.minus(start);
    if way.even {
        let side = reach.x.abs().max(reach.y.abs());
        reach = MaskVector::new(side.copysign(reach.x), side.copysign(reach.y));
    }
    let (center, size) = if way.from_middle {
        (start, reach.times(2.0))
    } else {
        (start.plus(reach.times(0.5)), reach)
    };
    let size = MaskVector::new(size.x.abs().round(), size.y.abs().round());
    let is_drawn = size.x >= LEAST_SIDE && size.y >= LEAST_SIDE;
    is_drawn.then_some(LaidArea { center, size })
}

/// Концы линии. `None` — рука ещё почти на месте.
fn drawn_line(start: MaskVector, hand: MaskVector, way: Way) -> Option<[MaskVector; 2]> {
    let hand = if way.even {
        even_turn(start, hand)
    } else {
        hand
    };
    let reach = hand.minus(start);
    let from = if way.from_middle {
        start.minus(reach)
    } else {
        start
    };
    let whole = |place: MaskVector| MaskVector::new(place.x.round(), place.y.round());
    (reach.length() >= LEAST_SIDE).then_some([whole(from), whole(hand)])
}

/// Кнопки стоят левее места, которое у видео занимает кнопка обрезки. В узком окне остаются
/// главные, а остальные фигуры берут плиткой.
/// Рисуют ли сейчас: кнопки фигур видны, пока открыта вкладка графики.
fn is_offered(state: &UiState) -> bool {
    state.library.tab == LibraryTab::Graphics
        && state.canvas.mode() == CanvasMode::Transform
        && state.title_tool.writing().is_none()
}

/// Сколько места в шапке нужно главным фигурам. Ноль — сейчас не рисуют.
pub(super) fn least_width(state: &UiState) -> f32 {
    if is_offered(state) {
        GAP * 4.0 + (BUTTON.x + GAP) * MAIN_KINDS.len() as f32
    } else {
        0.0
    }
}

fn buttons(ui: &mut Ui, strip: Rect, tool: &mut DrawTool, config: &AppConfig) {
    let right = strip.right() - CROP_BUTTON_WIDTH - GAP * 4.0;
    let left_of = |kinds: &[ShapeKind]| {
        let count = kinds.len() as f32;
        let left = right - BUTTON.x * count - GAP * (count - 1.0);
        (left >= strip.left()).then_some(left)
    };
    let sets = [&ShapeKind::ALL[..], &MAIN_KINDS[..]];
    let fitting = sets
        .into_iter()
        .find_map(|kinds| Some((kinds, left_of(kinds)?)));
    let Some((kinds, left)) = fitting else {
        return;
    };
    let theme = &config.theme;
    for (index, kind) in kinds.iter().copied().enumerate() {
        let corner = egui::pos2(
            left + index as f32 * (BUTTON.x + GAP),
            strip.center().y - BUTTON.y / 2.0,
        );
        let place = Rect::from_min_size(corner, BUTTON);
        let id = ui.make_persistent_id(("draw-shape-button", kind));
        let response = ui.interact(place, id, Sense::click());
        let is_taken = tool.kind() == Some(kind);
        let name = format!("Draw: {}", kind.label());
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, is_taken, &name)
        });
        let (fill, ink) = match (is_taken, response.hovered()) {
            (true, _) => (theme.accent, theme.on_accent),
            (false, true) => (theme.surface_hover, theme.text_primary),
            (false, false) => (theme.surface_raised, theme.text_secondary),
        };
        ui.painter().rect_filled(place, SMALL_RADIUS, fill);
        shape_art::paint(ui.painter(), place.shrink2(Vec2::new(5.0, 5.5)), kind, ink);
        if response.stays_here().on_hover_text(name).clicked() {
            tool.pick(kind);
        }
    }
}

/// Что рисуют чаще всего: эти кнопки остаются и в узком окне.
const MAIN_KINDS: [ShapeKind; 5] = [
    ShapeKind::Rectangle,
    ShapeKind::Ellipse,
    ShapeKind::Line,
    ShapeKind::Arrow,
    ShapeKind::Path,
];

#[cfg(test)]
mod tests {
    use super::*;

    fn area(hand: (f32, f32), way: Way) -> Option<LaidArea> {
        let start = MaskVector::new(100.0, 50.0);
        drawn_area(start, MaskVector::new(hand.0, hand.1), way)
    }

    fn laid(center: (f32, f32), size: (f32, f32)) -> Option<LaidArea> {
        Some(LaidArea {
            center: MaskVector::new(center.0, center.1),
            size: MaskVector::new(size.0, size.1),
        })
    }

    #[test]
    fn a_pull_becomes_a_box_whichever_way_it_goes() {
        let plain = Way::default();
        assert_eq!(
            area((300.0, 150.0), plain),
            laid((200.0, 100.0), (200.0, 100.0))
        );
        assert_eq!(
            area((-100.0, -50.0), plain),
            laid((0.0, 0.0), (200.0, 100.0))
        );
        assert_eq!(area((101.0, 300.0), plain), None, "дрогнула рука");
        let even = Way {
            even: true,
            ..plain
        };
        assert_eq!(area((0.0, 80.0), even), laid((50.0, 100.0), (100.0, 100.0)));
        let middle = Way {
            from_middle: true,
            ..plain
        };
        assert_eq!(
            area((150.0, 60.0), middle),
            laid((100.0, 50.0), (100.0, 20.0))
        );
    }
}
