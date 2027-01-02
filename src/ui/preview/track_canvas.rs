//! Слежение на кадре: рамка, которой обводят предмет, и путь того, за чем уже следят.
use super::{
    canvas::{
        CROP_BUTTON_WIDTH, CanvasPlacement, HANDLE_SIZE, ViewportTransform, clip_in_sight,
        overlay_button,
    },
    hint,
    surface_canvas::{self, ShownSurface},
    track_fix_canvas,
};
use crate::model::knowledge::KnownProject;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    editor::EditorAction,
    model::{
        mask::MaskVector,
        project::{DrawnBox, ObjectOnClip, Project},
        time::Time,
        tracking::{Corners, SurfaceFit, Trust},
    },
    state::{UiState, canvas::ProjectPoint, last_choice::LastChoice, surface_search::SurfacePhase},
};
use egui::{
    CursorIcon, Event, MouseWheelUnit, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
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
const PICK_HINT: &str = "Click a surface or drag a box around the object";
const RESIZE_HINT: &str = "Scroll for a larger or smaller surface";
/// Насколько закрашена поверхность под рукой.
const GLOW: f32 = 0.22;
/// Столько точек прокрутки меняют размер поверхности на один шаг.
const SCROLL_STEP: f32 = 40.0;

/// `None` — кадр свободен для других инструментов.
pub(super) fn show(
    ui: &mut Ui,
    placement: &CanvasPlacement,
    viewport: ViewportTransform,
    state: &mut UiState,
    document: &KnownProject<'_>,
    config: &AppConfig,
) -> Option<Vec<EditorAction>> {
    let brush = Brush {
        painter: ui.painter().with_clip_rect(placement.stage),
        viewport,
        config,
    };
    let at = document.shown_time(state.player.playhead());
    paint_objects(&brush, state, document, at);
    let Some(subject) = state.track_tool.subject() else {
        let fixed = state.track_tool.fixed_object();
        let whom = fixed.or(state.track_tool.fitted_object());
        let whom = whom.map(|own| protocol::ObjectId::TrackedObject(own.value()));
        return deed::about(ui, whom, |ui| {
            work_on_open(ui, placement, &brush, state, document, at)
        });
    };
    // Клип, для которого ищут, удалили или выделили другой: обводить больше незачем.
    let is_wanted = document
        .sole_subject(state.selection().clips())
        .is_some_and(|clip| clip.id() == subject.clip());
    if !is_wanted {
        state.track_tool.close();
        return None;
    }
    let controls = placement.controls;
    let button = controls.with_min_x(controls.right() - CROP_BUTTON_WIDTH);
    let cancel = overlay_button(ui, button, "Cancel", "Cancel tracking box", false, config);
    if cancel.stays_here().clicked() {
        state.track_tool.close();
        return Some(Vec::new());
    }
    draw_box(ui, placement.stage, &brush, state);
    Some(Vec::new())
}

/// Рамку открытого предмета возвращают на место или показывают, где его поверхность. Без просьбы
/// кадр остаётся другим инструментам.
fn work_on_open(
    ui: &mut Ui,
    placement: &CanvasPlacement,
    brush: &Brush<'_>,
    state: &mut UiState,
    document: &KnownProject<'_>,
    at: Time,
) -> Option<Vec<EditorAction>> {
    let fitted = state.track_tool.fitted_object();
    state.track_tool.fixed_object().or(fitted)?;
    let Some(shown) = open_on_clip(state, document, at) else {
        // Выделили другое или предмета больше нет: править нечего.
        let mut actions = Vec::new();
        surface_canvas::release(state, &mut actions);
        state.track_tool.stop_fixing();
        state.track_tool.stop_fitting();
        return Some(actions);
    };
    let is_repairing = state
        .track_tool
        .open_object()
        .is_some_and(|object| state.track_tool.is_repairing(object));
    let is_seen = !is_repairing && clip_in_sight(document, shown.clip().id(), at).is_some();
    let shown = is_seen.then_some(&shown);
    if let Some(object) = fitted {
        let known = document.tracked_objects().get(object);
        let surface = shown.zip(known).map(|(shown, known)| ShownSurface {
            object,
            fit: known.surface(),
            shown,
            at,
        });
        return Some(surface_canvas::show(
            ui,
            placement,
            brush,
            state,
            surface.as_ref(),
        ));
    }
    track_fix_canvas::show(ui, placement, brush, state, shown, at);
    Some(Vec::new())
}

/// Углы, которые сейчас ставят. `None` — никаких, или предмета на этом кадре не видно.
pub(super) fn corners_in_hand(state: &UiState, document: &KnownProject<'_>) -> Option<Corners> {
    let object = state.track_tool.fitted_object()?;
    let at = document.shown_time(state.player.playhead());
    let shown = open_on_clip(state, document, at)?;
    clip_in_sight(document, shown.clip().id(), at)?;
    let known = document.tracked_objects().get(object)?;
    Some(shown.outline_at(at, known.surface()))
}

/// Открытый предмет на том клипе, который показывает его рядом с выделенным.
fn open_on_clip<'a>(
    state: &UiState,
    document: &'a KnownProject<'a>,
    at: Time,
) -> Option<ObjectOnClip<'a>> {
    let selected = document.sole_subject(state.selection().clips())?;
    let object = state.track_tool.open_object()?;
    // Предмет, которого нет ни в полосках, ни в инспекторе выделенного, на кадре был бы загадкой.
    let mut listed = document.objects_shown_with(selected).into_iter();
    listed.find(|known| known.id() == object)?;
    let host = document.host_near(selected.id(), object, at)?;
    let known = document.tracked_objects().get(object)?;
    document.object_on_clip(
        host.id(),
        known.path(),
        known.outline(),
        document.knowledge(),
    )
}

/// Ведёт рамку от нажатия до отпускания.
fn draw_box(ui: &mut Ui, stage: Rect, brush: &Brush<'_>, state: &mut UiState) {
    let id = ui.make_persistent_id("preview_track_box");
    let response = ui.interact(stage, id, Sense::drag());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Object on the frame"));
    let response = response.leads_to(&["tracking.object.search"]);
    ui.set_cursor_icon(CursorIcon::Crosshair);
    let place = |pointer| brush.in_project(pointer);
    let pointer = response.interact_pointer_pos();
    let is_pressed = ui.input(|input| input.pointer.primary_pressed());
    if response.is_pointer_button_down_on()
        && is_pressed
        && let Some(pointer) = pointer
    {
        state.track_tool.press(place(pointer));
    }
    let Some(corner) = state.track_tool.corner() else {
        point_at_surface(ui, &response, brush, state);
        hint::paint(&brush.painter, stage, &hint_for(state), brush.config);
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
        let surfaces = &mut state.track_tool.surfaces;
        if surfaces.phase != SurfacePhase::Off {
            surfaces.pick(corner);
        }
        return;
    }
    let (first, last) = (place(drawn.min), place(drawn.max));
    state.track_tool.finish(DrawnBox {
        center: first.plus(last).times(0.5),
        size: last.minus(first),
    });
}

/// Подсвечивает поверхность под рукой и меняет её размер прокруткой.
fn point_at_surface(ui: &Ui, response: &Response, brush: &Brush<'_>, state: &mut UiState) {
    let surfaces = &mut state.track_tool.surfaces;
    match response.hover_pos() {
        Some(pointer) => surfaces.hover(brush.in_project(pointer)),
        None => surfaces.leave(),
    }
    if response.hovered() {
        let scrolled = ui.input(|input| {
            let notches = input.events.iter().filter_map(|event| match event {
                Event::MouseWheel { unit, delta, .. } => Some(match unit {
                    MouseWheelUnit::Point => delta.y / SCROLL_STEP,
                    MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
                }),
                _ => None,
            });
            notches.sum::<f32>()
        });
        if scrolled != 0.0 {
            // Тачпад шлёт мелкие доли, колесо — целые щелчки: шаг один и там и там.
            surfaces.resize(if scrolled > 0.0 { 1 } else { -1 });
        }
    }
    if let Some(surface) = surfaces.current() {
        brush.glow(&surface.on_frame.0.map(|corner| brush.on_screen(corner)));
    }
}

/// Что сейчас умеет рука на кадре.
fn hint_for(state: &UiState) -> String {
    let surfaces = &state.track_tool.surfaces;
    match surfaces.phase {
        SurfacePhase::Off | SurfacePhase::Failed => HINT.to_owned(),
        SurfacePhase::Looking { share } => {
            format!("{HINT} · Finding surfaces… {:.0}%", share * 100.0)
        }
        SurfacePhase::Ready if surfaces.can_resize(1) || surfaces.can_resize(-1) => {
            format!("{PICK_HINT} · {RESIZE_HINT}")
        }
        SurfacePhase::Ready => PICK_HINT.to_owned(),
    }
}

/// Рамки идущих поисков и открытого предмета. Их видно, пока выделен клип, к которому они
/// относятся: на чужом кадре они только мешали бы.
fn paint_objects(brush: &Brush<'_>, state: &mut UiState, document: &KnownProject<'_>, at: Time) {
    let Some(selected) = document.sole_subject(state.selection().clips()) else {
        return;
    };
    let tool = &state.track_tool;
    for search in tool.searches_on(selected.id()) {
        let path = search.path.as_ref();
        if let Some(path) = path
            && let Some(shown) =
                document.object_on_clip(search.clip, path, &search.outline, document.knowledge())
        {
            // Поправки углов относятся к прежнему пути, а не к тому, который ещё ищут.
            paint_object(brush, document, &shown, &SurfaceFit::default(), at);
        }
    }
    // Предмет, который чинят, уже показал поиск, а поправляемую рамку рисует её инструмент.
    let open = tool.open_object().filter(|it| !tool.is_repairing(*it));
    let known = open.and_then(|object| document.tracked_objects().get(object));
    if let Some(known) = known
        && let Some(shown) = open_on_clip(state, document, at)
    {
        if tool.fixed_object().is_some() {
            // Возвращают рамку самого трекера, поэтому и путь здесь его.
            brush.path(&shown, &SurfaceFit::default());
        } else if tool.fitted_object().is_none() {
            // Под углами поверхности линия пути только мешала бы.
            paint_object(brush, document, &shown, known.surface(), at);
        }
    }
    // Чинят предмет или поправляют его углы — он на кадре тоже, только рисует его другой инструмент.
    let host = open_on_clip(state, document, at).map(|shown| shown.clip().id());
    if let Some(open) = tool.open_object()
        && host.is_some_and(|host| clip_in_sight(document, host, at).is_some())
    {
        state.see(LastChoice::Tracked(open));
    }
}

/// `fit` — поправленные углы поверхности: без них на кадре осталась бы рамка, которой человек уже не
/// верит.
fn paint_object(
    brush: &Brush<'_>,
    document: &Project,
    shown: &ObjectOnClip<'_>,
    fit: &SurfaceFit,
    at: Time,
) {
    if clip_in_sight(document, shown.clip().id(), at).is_none() {
        return;
    }
    brush.path(shown, fit);
    let Some(trust) = shown.trust_at(at) else {
        return;
    };
    let corners = shown.outline_at(at, fit).0;
    let corners = corners.map(|corner| brush.on_screen(corner));
    // Пунктир: предмета не видно, и рамка стоит по догадке.
    if trust == Trust::Hidden {
        brush.dashes(&closed(&corners));
    } else {
        brush.outline(&corners);
    }
}

fn closed(corners: &[Pos2; 4]) -> Vec<Pos2> {
    let mut outline = corners.to_vec();
    outline.push(corners[0]);
    outline
}

pub(super) struct Brush<'a> {
    pub(super) painter: Painter,
    pub(super) viewport: ViewportTransform,
    pub(super) config: &'a AppConfig,
}

impl Brush<'_> {
    pub(super) fn in_project(&self, pointer: Pos2) -> MaskVector {
        let ProjectPoint { x, y } = self.viewport.viewport_to_project(pointer);
        MaskVector::new(x, y)
    }

    /// Поверхность, которую возьмёт щелчок.
    pub(super) fn glow(&self, corners: &[Pos2; 4]) {
        let fill = self.config.theme.accent.gamma_multiply(GLOW);
        let shape = Shape::convex_polygon(corners.to_vec(), fill, Stroke::NONE);
        self.painter.add(shape);
        self.outline(corners);
    }

    pub(super) fn outline(&self, corners: &[Pos2; 4]) {
        self.line(closed(corners), LINE);
    }

    /// Уголок, за который рамку тянут.
    pub(super) fn handle(&self, corner: Pos2) {
        let theme = &self.config.theme;
        let area = Rect::from_center_size(corner, Vec2::splat(HANDLE_SIZE));
        self.painter.rect_filled(area, 2.0, theme.overlay_text);
    }

    /// Тонкая линия, которая не спорит с картинкой.
    pub(super) fn faint(&self, from: Pos2, to: Pos2) {
        let shade = self.config.theme.stage_bg.gamma_multiply(SHADE);
        let wide = Stroke::new(1.0 + 2.0 * SHADE_WIDTH, shade);
        let line = Stroke::new(1.0, self.config.theme.overlay_text);
        for stroke in [wide, line] {
            self.painter.line_segment([from, to], stroke);
        }
    }

    pub(super) fn on_screen(&self, place: MaskVector) -> Pos2 {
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

    /// Линия вокруг предмета, который возьмёт щелчок.
    pub(super) fn contour(&self, path: Vec<Pos2>) {
        self.line(path, LINE);
    }

    pub(super) fn frame(&self, area: Rect) {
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
    fn path(&self, shown: &ObjectOnClip<'_>, fit: &SurfaceFit) {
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
            let place = self.on_screen(shown.middle_at(at, fit));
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
