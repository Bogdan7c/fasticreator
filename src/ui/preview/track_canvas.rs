//! Слежение на кадре: рамка, которой обводят предмет, и путь того, за чем уже следят.
use super::{
    canvas::{
        CROP_BUTTON_WIDTH, CanvasPlacement, ViewportTransform, clip_in_sight, overlay_button,
    },
    hint,
};
use crate::{
    config::AppConfig,
    model::{
        mask::MaskVector,
        project::{DrawnBox, ObjectOnClip, Project},
        time::Time,
        tracking::Trust,
    },
    state::{UiState, canvas::ProjectPoint},
};
use egui::{
    CursorIcon, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType,
};

/// Рамка меньше этого, в точках экрана, — случайный щелчок.
const SMALLEST_BOX: f32 = 8.0;
/// Тёмная подложка под линиями: ширина с каждой стороны и плотность.
const SHADE_WIDTH: f32 = 1.0;
const SHADE: f32 = 0.55;
const LINE: f32 = 1.5;
const DASH: f32 = 5.0;
/// Точек на линии пути. Чаще их глаз уже не различает.
const PATH_STEPS: i64 = 160;
const HINT: &str = "Drag a box around the object to follow";

/// Свободен ли кадр для других инструментов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    Free,
    Taken,
}

pub(super) fn show(
    ui: &mut Ui,
    placement: &CanvasPlacement,
    viewport: ViewportTransform,
    state: &mut UiState,
    document: &Project,
    config: &AppConfig,
) -> Stage {
    let brush = Brush {
        painter: ui.painter().with_clip_rect(placement.stage),
        viewport,
        config,
    };
    let at = document.shown_time(state.player.playhead());
    paint_objects(&brush, state, document, at);
    let Some(subject) = state.track_tool.subject() else {
        return Stage::Free;
    };
    // Клип, для которого ищут, удалили или выделили другой: обводить больше незачем.
    let is_wanted = document
        .sole_subject(state.selection().clips())
        .is_some_and(|clip| clip.id() == subject.clip());
    if !is_wanted {
        state.track_tool.close();
        return Stage::Free;
    }
    let controls = placement.controls;
    let button = controls.with_min_x(controls.right() - CROP_BUTTON_WIDTH);
    if overlay_button(ui, button, "Cancel", "Cancel tracking box", false, config).clicked() {
        state.track_tool.close();
        return Stage::Taken;
    }
    draw_box(ui, placement.stage, &brush, state);
    Stage::Taken
}

/// Ведёт рамку от нажатия до отпускания.
fn draw_box(ui: &mut Ui, stage: Rect, brush: &Brush<'_>, state: &mut UiState) {
    let id = ui.make_persistent_id("preview_track_box");
    let response = ui.interact(stage, id, Sense::drag());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Object on the frame"));
    ui.set_cursor_icon(CursorIcon::Crosshair);
    let place = |pointer| {
        let ProjectPoint { x, y } = brush.viewport.viewport_to_project(pointer);
        MaskVector::new(x, y)
    };
    let pointer = response.interact_pointer_pos();
    let is_pressed = ui.input(|input| input.pointer.primary_pressed());
    if response.is_pointer_button_down_on()
        && is_pressed
        && let Some(pointer) = pointer
    {
        state.track_tool.press(place(pointer));
    }
    let Some(corner) = state.track_tool.corner() else {
        hint::paint(&brush.painter, stage, HINT, brush.config);
        return;
    };
    let Some(pointer) = pointer else {
        // Кнопку отпустили за окном: рамку начинают заново.
        state.track_tool.drop_corner();
        return;
    };
    let start = brush.on_screen(corner);
    let drawn = Rect::from_two_pos(start, pointer);
    if ui.input(|input| input.pointer.primary_down()) {
        brush.frame(drawn);
        return;
    }
    if drawn.width() < SMALLEST_BOX || drawn.height() < SMALLEST_BOX {
        state.track_tool.drop_corner();
        return;
    }
    let (first, last) = (place(drawn.min), place(drawn.max));
    state.track_tool.finish(DrawnBox {
        center: first.plus(last).times(0.5),
        size: last.minus(first),
    });
}

/// Рамки идущих поисков и открытого предмета. Их видно, пока выделен клип, к которому они
/// относятся: на чужом кадре они только мешали бы.
fn paint_objects(brush: &Brush<'_>, state: &UiState, document: &Project, at: Time) {
    let Some(selected) = document.sole_subject(state.selection().clips()) else {
        return;
    };
    let tool = &state.track_tool;
    for search in tool.searches_on(selected.id()) {
        let path = search.path.as_ref();
        if let Some(path) = path
            && let Some(shown) = document.object_on_clip(search.clip, path, &search.outline)
        {
            paint_object(brush, document, &shown, at);
        }
    }
    let host = tool
        .open_object()
        .and_then(|object| Some((object, document.host_near(selected.id(), object, at)?.id())));
    if let Some((object, host)) = host
        && let Some(known) = document.tracked_objects().get(object)
        && let Some(shown) = document.object_on_clip(host, known.path(), known.outline())
    {
        paint_object(brush, document, &shown, at);
    }
}

fn paint_object(brush: &Brush<'_>, document: &Project, shown: &ObjectOnClip<'_>, at: Time) {
    if clip_in_sight(document, shown.clip().id(), at).is_none() {
        return;
    }
    brush.path(shown);
    let Some(trust) = shown.trust_at(at) else {
        return;
    };
    let corners = shown.corners_at(at).map(|corner| brush.on_screen(corner));
    let mut outline = corners.to_vec();
    outline.push(corners[0]);
    // Пунктир: предмета не видно, и рамка стоит по догадке.
    if trust == Trust::Hidden {
        brush.dashes(&outline);
    } else {
        brush.line(outline, LINE);
    }
}

struct Brush<'a> {
    painter: Painter,
    viewport: ViewportTransform,
    config: &'a AppConfig,
}

impl Brush<'_> {
    fn on_screen(&self, place: MaskVector) -> Pos2 {
        let point = ProjectPoint {
            x: place.x,
            y: place.y,
        };
        self.viewport.project_to_viewport(point)
    }

    /// Акцентная линия с тёмной подложкой: иначе она теряется на картинке того же цвета.
    fn line(&self, path: Vec<Pos2>, width: f32) {
        let theme = &self.config.theme;
        let shade = theme.stage_bg.gamma_multiply(SHADE);
        let shade = Stroke::new(width + 2.0 * SHADE_WIDTH, shade);
        self.painter.add(Shape::line(path.clone(), shade));
        let line = Stroke::new(width, theme.accent);
        self.painter.add(Shape::line(path, line));
    }

    fn dashes(&self, path: &[Pos2]) {
        let line = Stroke::new(LINE, self.config.theme.accent);
        let dashes = Shape::dashed_line(path, line, DASH, DASH);
        self.painter.extend(dashes);
    }

    fn frame(&self, area: Rect) {
        let theme = &self.config.theme;
        let shade = Stroke::new(
            LINE + 2.0 * SHADE_WIDTH,
            theme.stage_bg.gamma_multiply(SHADE),
        );
        let line = Stroke::new(LINE, theme.accent);
        for stroke in [shade, line] {
            self.painter
                .rect_stroke(area, 0.0, stroke, StrokeKind::Middle);
        }
    }

    /// Линия, по которой едет середина предмета. Там, где предмета не видно, она прерывистая.
    fn path(&self, shown: &ObjectOnClip<'_>) {
        let (start, end) = (shown.clip().start(), shown.clip().end());
        let length = end.ticks() - start.ticks();
        let steps = (0..=PATH_STEPS).map(|step| {
            let passed = (length as i128 * i128::from(step) / i128::from(PATH_STEPS)) as i64;
            let last = end.ticks() - 1;
            Time::from_ticks((start.ticks() + passed).min(last))
        });
        let mut run: Vec<Pos2> = Vec::new();
        let mut is_seen = None;
        for at in steps {
            let sees = shown.trust_at(at).map(|trust| trust != Trust::Hidden);
            let place = self.on_screen(shown.pose_at(at).place);
            if sees != is_seen {
                // Новый кусок начинается там, где кончился прежний: в линии нет дыр.
                let joint = run.last().copied();
                self.stretch(std::mem::take(&mut run), is_seen);
                run.extend(joint.filter(|_| is_seen.is_some()));
                is_seen = sees;
            }
            run.push(place);
        }
        self.stretch(run, is_seen);
    }

    fn stretch(&self, points: Vec<Pos2>, is_seen: Option<bool>) {
        if points.len() < 2 {
            return;
        }
        match is_seen {
            Some(true) => {
                let faint = self.config.theme.overlay_text;
                let shade = self.config.theme.stage_bg.gamma_multiply(SHADE);
                let wide = Stroke::new(1.0 + 2.0 * SHADE_WIDTH, shade);
                self.painter.add(Shape::line(points.clone(), wide));
                self.painter
                    .add(Shape::line(points, Stroke::new(1.0, faint)));
            }
            Some(false) => self.dashes(&points),
            // Этой части файла не смотрели: линии там нет.
            None => {}
        }
    }
}
