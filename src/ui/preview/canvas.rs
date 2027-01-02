//! Редакторский overlay поверх preview: project↔viewport mapping, hit-test и pointer-жесты.
//!
//! Этот модуль рисует только egui-слой после уже представленной preview texture. Он не передаёт
//! фигуры в `PreviewPipeline`, поэтому рамка и ручки никогда не попадают в экспорт.

// Импортируем геометрию, painter и lifecycle pointer-жеста из egui.
use crate::model::knowledge::KnownProject;
use crate::widgets::clicks::is_double_click;
use crate::widgets::deed::{self, LeadsTo as _};
use egui::{
    Align2, CursorIcon, FontId, Painter, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2,
    WidgetInfo, WidgetType,
};

// Импортируем тему: overlay не хранит свои цвета или размеры панели.
use crate::config::AppConfig;
use crate::theme::shape::SMALL_RADIUS;
// Импортируем документальное действие: жесты возвращают его владельцу controller/history.
use crate::editor::EditorAction;
use crate::engine::{shape_area, untouched_area, visible_area};
// Импортируем transform с валидацией crop и тип выравнивания остаётся в модели.
use crate::model::clip_style::{ClipStyle, CropEdge, CropInsets};
// Импортируем клип и дорожку для проверки совместимости и доступности в текущем кадре.
use crate::model::ids::ClipId;
use crate::model::mask::MaskVector;
use crate::model::media::MediaKind;
use crate::model::project::{Clip, LaidArea, Project, Track, TrackKind};
// Импортируем точный размер кадра проекта: mapping не использует фиксированный 16:9.
use crate::model::settings::FrameSize;
use crate::model::time::Time;
use crate::model::tracking::projected;
// Импортируем состояние pointer-жеста и независимый режим crop.
use crate::state::canvas::{CanvasGesture, CanvasMode, CanvasOperation, ProjectPoint};
// Импортируем корневое состояние: selection, playhead и canvas-state живут в одном UI owner.
use crate::state::UiState;
use crate::state::last_choice::LastChoice;
use crate::workspace::FrameSnapSettings;

use super::{
    aim_canvas, color_canvas,
    course::{self, Course},
    draw_canvas,
    guides::{self, GuideLine, Guides},
    mask_canvas, particles_canvas, path_canvas, physics_canvas, pick_canvas, pins_canvas,
    pivot_canvas, ripple_canvas, shape_canvas,
    title_canvas::{self, TypingPlace},
    title_sides, track_canvas, zones_canvas,
};
use crate::editor::follow_edit::commands_for_shown_look;
use crate::editor::style_edit::EditMoment;
use projection::Projection;

pub(super) const CROP_BUTTON_WIDTH: f32 = 60.0;
// Экранный размер hit-зоны угловых handles. Это размер интеракции, а не смещение изображения.
pub(super) const HANDLE_SIZE: f32 = 12.0;
/// Черта посередине стороны показывает, что рамку обрезки можно тянуть и за сторону.
const EDGE_HANDLE_LENGTH: f32 = 28.0;
const EDGE_HANDLE_WIDTH: f32 = 5.0;
// Экранное расстояние rotation-handle над верхней гранью объекта.
const ROTATION_HANDLE_OFFSET: f32 = 28.0;
/// Кружок в центре объекта: за него удобно целиться при перетаскивании.
const CENTER_MARK_RADIUS: f32 = 6.0;

// Общая геометрическая связь трёх пространств: project → viewport и обратно.
//
// `frame_rect` уже включает aspect ratio, fit и viewport zoom. Поэтому объектный transform
// никогда не знает, в каком окне он рисуется, а reverse mapping работает для 16:9 и 9:16 одинаково.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportTransform {
    // Реальный rect preview в экранных точках после fit и zoom.
    frame_rect: Rect,
    // Размер системы координат документа в пикселях проекта.
    frame_size: FrameSize,
    // Сколько экранных точек приходится на один пиксель проекта.
    points_per_project_pixel: f32,
    /// Перспектива клипа, чьи координаты отсчитывают: он лежит на поверхности предмета.
    laid: Projection,
}

impl ViewportTransform {
    // Строим mapping по уже рассчитанному rect preview, не дублируя fit/zoom в overlay.
    pub fn new(frame_rect: Rect, frame_size: FrameSize) -> Self {
        // Aspect-correct rect имеет одинаковый масштаб по обеим осям; ширина устойчивее к округлению.
        let points_per_project_pixel = frame_rect.width() / frame_size.width() as f32;
        Self {
            frame_rect,
            frame_size,
            points_per_project_pixel,
            laid: Projection::STILL,
        }
    }

    /// То же место экрана, но координаты теперь считаются на плоскости, где лежит клип. Рамка и
    /// ручки остаются плоскими, а рисуются и ловятся там, где их видно.
    pub(super) const fn on_plane(self, laid: Projection) -> Self {
        Self { laid, ..self }
    }

    // Переводим координату проекта с началом в центре кадра в экранную точку viewport.
    pub fn project_to_viewport(self, project: ProjectPoint) -> Pos2 {
        let project = carried(&self.laid, project);
        Pos2::new(
            self.frame_rect.center().x + project.x * self.points_per_project_pixel,
            self.frame_rect.center().y + project.y * self.points_per_project_pixel,
        )
    }

    // Переводим экранную точку в координату проекта с началом в центре кадра.
    pub fn viewport_to_project(self, viewport: Pos2) -> ProjectPoint {
        let project = ProjectPoint {
            x: (viewport.x - self.frame_rect.center().x) / self.points_per_project_pixel,
            y: (viewport.y - self.frame_rect.center().y) / self.points_per_project_pixel,
        };
        let back = self.laid.back();
        back.map_or(project, |back| carried(&back, project))
    }

    /// Место всего кадра на экране.
    pub const fn frame(self) -> Rect {
        self.frame_rect
    }

    // Отдаём размер проекта: его использует object geometry, а не разрешение viewport.
    pub const fn frame_size(self) -> FrameSize {
        self.frame_size
    }
}

/// Точка после перевода плоскости. За горизонтом её на экране нет: там она остаётся где была.
fn carried(by: &Projection, point: ProjectPoint) -> ProjectPoint {
    if *by == Projection::STILL {
        return point;
    }
    let place = MaskVector::new(point.x, point.y);
    projected(by, place).map_or(point, |place| ProjectPoint {
        x: place.x,
        y: place.y,
    })
}

// Геометрия конкретного transform в пространстве проекта; она не содержит экранных смещений.
#[derive(Debug, Clone, Copy)]
pub(super) struct ObjectGeometry {
    // Центр объекта в координатах проекта.
    center: ProjectPoint,
    // Полуразмер после независимого X/Y scale.
    pub(super) half_size: Vec2,
    // Поворот объекта в радианах.
    radians: f32,
    grips: Grips,
}

impl ObjectGeometry {
    // Собираем объект из document-owned style и настоящего размера проекта.
    pub(super) fn from_style(style: &ClipStyle, frame: FrameSize) -> Self {
        let middle = style.middle();
        Self {
            center: ProjectPoint {
                x: middle.x,
                y: middle.y,
            },
            half_size: Vec2::new(
                frame.width() as f32 * style.scale_x() / 200.0,
                frame.height() as f32 * style.scale_y() / 200.0,
            ),
            radians: style.rotation.to_radians(),
            grips: Grips::RotationAndScale,
        }
    }

    /// Рамка вокруг фигуры: `area` задана от середины клипа, пока он не увеличен. Углами такой рамки
    /// распоряжается сама фигура.
    fn of_area(style: &ClipStyle, area: LaidArea) -> Self {
        let center = style.on_frame(area.center);
        Self {
            center: ProjectPoint {
                x: center.x,
                y: center.y,
            },
            half_size: Vec2::new(
                area.size.x * style.scale_x() / 200.0,
                area.size.y * style.scale_y() / 200.0,
            ),
            radians: style.rotation.to_radians(),
            grips: Grips::Rotation,
        }
    }

    // Переводим локальную точку transform в project-space.
    pub(super) fn local_to_project(self, local: Vec2) -> ProjectPoint {
        let (sin, cos) = self.radians.sin_cos();
        ProjectPoint {
            x: self.center.x + local.x * cos - local.y * sin,
            y: self.center.y + local.x * sin + local.y * cos,
        }
    }

    // Переводим project-space обратно в локальную систему объекта для scale/crop maths.
    pub(super) fn project_to_local(self, project: ProjectPoint) -> Vec2 {
        let (sin, cos) = self.radians.sin_cos();
        let delta_x = project.x - self.center.x;
        let delta_y = project.y - self.center.y;
        Vec2::new(
            delta_x * cos + delta_y * sin,
            -delta_x * sin + delta_y * cos,
        )
    }

    // Возвращаем четыре вершины внешней transform-рамки по часовой стрелке.
    fn outer_corners(self) -> [ProjectPoint; 4] {
        self.local_corners(
            -self.half_size.x,
            self.half_size.x,
            -self.half_size.y,
            self.half_size.y,
        )
    }

    // Возвращаем видимую crop-рамку внутри transform-объекта.
    fn crop_corners(self, crop: CropInsets) -> [ProjectPoint; 4] {
        let width = self.half_size.x * 2.0;
        let height = self.half_size.y * 2.0;
        self.local_corners(
            -self.half_size.x + width * crop.left(),
            self.half_size.x - width * crop.right(),
            -self.half_size.y + height * crop.top(),
            self.half_size.y - height * crop.bottom(),
        )
    }

    // Строим четыре проектные вершины из локальных границ прямоугольника.
    fn local_corners(self, left: f32, right: f32, top: f32, bottom: f32) -> [ProjectPoint; 4] {
        [
            self.local_to_project(Vec2::new(left, top)),
            self.local_to_project(Vec2::new(right, top)),
            self.local_to_project(Vec2::new(right, bottom)),
            self.local_to_project(Vec2::new(left, bottom)),
        ]
    }

    // Проверяем hit-test тела в локальной системе: поворот не делает его axis-aligned на экране.
    pub(super) fn contains_project_point(self, project: ProjectPoint) -> bool {
        let local = self.project_to_local(project);
        local.x.abs() <= self.half_size.x && local.y.abs() <= self.half_size.y
    }
}

/// Что рамка умеет сама.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grips {
    RotationAndScale,
    /// Углами рамки распоряжается сама фигура.
    Rotation,
    /// Рамки нет вовсе.
    Nothing,
}

// Совместимый выбранный клип: его можно править именно в текущем preview-кадре.
struct EditableTarget<'a> {
    // Read-only clip, из которого canvas каждый кадр получает актуальный документный style.
    clip: &'a Clip,
    // Crop имеет смысл только для визуального видеопотока, не для text overlay.
    crop_supported: bool,
}

/// Где стоят части холста.
pub(super) struct CanvasPlacement {
    /// Область кадра до обрезки: при увеличении кадр бывает больше неё.
    pub(super) stage: Rect,
    /// Полоса заголовка под кнопки обрезки. В самом кадре они закрыли бы ручку его угла.
    pub(super) controls: Rect,
}

// Рисуем overlay и возвращаем document actions в правильном порядке begin → command → commit.
pub(super) fn show(
    ui: &mut Ui,
    placement: CanvasPlacement,
    // Общий mapping project↔viewport для painter, hit-test и drag.
    viewport: ViewportTransform,
    // UI owner selection, playhead, crop mode и start snapshots.
    state: &mut UiState,
    // Документ только читается: canvas отдаёт команды, но не пишет clip напрямую.
    document: &KnownProject<'_>,
    // Тема и chrome preview.
    config: &AppConfig,
) -> Vec<EditorAction> {
    // Список действий сразу пригоден владельцу `EditorApp::apply_actions`.
    let mut actions = Vec::new();
    // Плитку несут над картинкой: ручки и рамки под ней только мешали бы.
    if aim_canvas::show(ui, &placement, viewport, state, document, config) {
        return actions;
    }
    // Открытая маска забирает просмотр себе: её ручки и рамка клипа мешали бы друг другу.
    if let Some(actions) = deed::leading(
        ui,
        &[
            "mask.set",
            "mask.reshape",
            "mask.edit_points",
            "mask.add",
            "mask.remove",
            "key.set",
        ],
        |ui| mask_canvas::show(ui, &placement, viewport, state, document, config),
    ) {
        // Печатать под ручками маски негде, а недопечатанный титр остался бы без анимации.
        state.title_tool.finish_writing();
        return actions;
    }
    if let Some(actions) = deed::leading(ui, &["pin.set", "pin.add", "key.set"], |ui| {
        pins_canvas::show(ui, &placement, viewport, state, document, config)
    }) {
        state.title_tool.finish_writing();
        return actions;
    }
    if let Some(actions) = deed::leading(ui, &["tracking.edit_surface", "tracking.mend"], |ui| {
        track_canvas::show(ui, &placement, viewport, state, document, config)
    }) {
        return actions;
    }
    if let Some(actions) = deed::leading(ui, &["effect.set", "effect.add", "key.set"], |ui| {
        color_canvas::show(ui, &placement, viewport, state, document, config)
    }) {
        return actions;
    }
    if let Some(actions) = deed::leading(ui, &["clip.insert", "clip.connect"], |ui| {
        draw_canvas::show(ui, &placement, viewport, state, document, config)
    }) {
        return actions;
    }
    if let Some(actions) = deed::leading(ui, &["title.replace_text", "title.write"], |ui| {
        title_canvas::show(ui, &placement, viewport, state, document, config)
    }) {
        return actions;
    }
    let frame_area = placement.stage;
    // Базовый rect регистрируется первым: toolbar ниже получит приоритет над canvas drag-capture.
    let response = ui.interact(
        frame_area,
        ui.make_persistent_id("preview_editor_overlay_pointer_capture"),
        Sense::drag(),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Project frame"));
    let response = response.leads_to(&["clip.set_look", "key.set", "path.set_point"]);
    // Двойной щелчок по титру — печатать прямо в кадре. Первые нажатия ещё двигают клип, но
    // без движения мыши правок от них нет.
    if response.contains_pointer()
        && is_double_click(ui.ctx(), PointerButton::Primary)
        && let Some(pointer) = response.ctx.pointer_interact_pos()
        && title_canvas::start(
            ui,
            viewport,
            state,
            document,
            pointer,
            // Щелчок по линии пути ставит на ней точку: печатают тогда только по буквам.
            if path_canvas::is_under_hand(ui, state, document) {
                TypingPlace::Letters
            } else {
                TypingPlace::WholeFrame
            },
        )
    {
        state.canvas.finish_pointer_gesture();
        actions.push(EditorAction::CommitGesture);
        return actions;
    }
    // Сначала обслуживаем crop toolbar: Cancel остаётся доступен даже если selection успел исчезнуть.
    // Спрятанный на время поиска клип не виден, и его ручки висели бы в пустоте.
    let covered = state.track_tool.covering_clip();
    let target =
        editable_target(document, state).filter(|target| Some(target.clip.id()) != covered);
    // Клип обрезки ушёл из кадра или выделен другой: сделанное остаётся, режим закрывается.
    if let Some(subject) = state.canvas.crop_subject()
        && target.as_ref().map(|target| target.clip.id()) != Some(subject)
    {
        state.canvas.finish_crop_mode();
        actions.push(EditorAction::CommitGesture);
    }
    show_crop_controls(
        ui,
        placement.controls,
        state,
        target
            .as_ref()
            .filter(|target| target.crop_supported)
            .map(|target| target.clip.id()),
        config,
        &mut actions,
    );
    // Painter явно режется областью preview: увеличенный zoom не рисует handles на соседних панелях.
    let painter = ui.painter().with_clip_rect(frame_area);
    // Актуальный style вычисляет домен в playhead: overlay не заводит вторую интерполяцию.
    let at = document.shown_time(state.player.playhead());
    let picking = pick_canvas::PickStage {
        painter: &painter,
        viewport,
        document,
        at,
        config,
    };
    // Несовместимый, locked, hidden или неактивный в playhead клип не получает ни hit-test, ни capture.
    let Some(target) = target else {
        pick_canvas::show(ui, &response, &picking, None, state);
        actions.extend(deed::leading(ui, &["effect.set", "key.set"], |ui| {
            ripple_canvas::show_on_layer(ui, &picking, frame_area, state)
        }));
        return actions;
    };
    let sights = document.sights_of(target.clip.id(), document.knowledge());
    let evaluated_style = target.clip.shown_style_at(at, &sights);
    let viewport = viewport.on_plane(target.clip.laid_at(at, &sights));
    // Масштаб, поворот и место у копий общие, поэтому держат их все разом. Обрезка же идёт до
    // копирования: её рамка стоит на одной картинке.
    let wall = (target.clip.copies().is_some() && state.canvas.mode() == CanvasMode::Transform)
        .then(|| visible_area(document, target.clip, at, document.knowledge()))
        .flatten();
    let area = shape_area(target.clip, at, &sights).filter(|_| wall.is_none());
    let held = wall.unwrap_or_else(|| held_area(document, target.clip, at, state.canvas.mode()));
    let course = match wall {
        Some(_) => Course::default(),
        None => Course::of(target.clip, at, &sights, viewport),
    };
    let geometry = match area {
        // У линии рамки нет: её держат за концы.
        Some(area) if course::is_line(target.clip) => ObjectGeometry {
            grips: Grips::Nothing,
            ..ObjectGeometry::of_area(&evaluated_style, area)
        },
        Some(area) => {
            let area = course::frame_around(target.clip, area, &evaluated_style, viewport);
            ObjectGeometry::of_area(&evaluated_style, area)
        }
        // Силу держат за стрелку или за край круга, а её картинки, которую можно растянуть, нет.
        None if target.clip.is_force() => ObjectGeometry {
            grips: Grips::Nothing,
            ..ObjectGeometry::of_area(&evaluated_style, held)
        },
        None => ObjectGeometry {
            grips: Grips::RotationAndScale,
            ..ObjectGeometry::of_area(&evaluated_style, held)
        },
    };
    // Сначала рисуем контур, затем handles: handles остаются самыми читаемыми.
    state.see(LastChoice::Clips);
    draw_overlay(
        &painter,
        frame_area,
        viewport,
        geometry,
        &evaluated_style,
        state.canvas.mode(),
        config,
    );
    // Отметка центра нужна, пока объект ведут рукой: в покое она закрывала бы буквы титра.
    if state.canvas.gesture().is_some() {
        painter.circle_stroke(
            viewport.project_to_viewport(geometry.center),
            CENTER_MARK_RADIUS,
            Stroke::new(1.5, config.theme.overlay_text),
        );
    }
    // Путь и точка вращения стоят поверх рамки: пока рука на них, сам клип не двигается.
    if state.canvas.mode() == CanvasMode::Transform {
        let stage = path_canvas::Stage {
            painter: &painter,
            area: frame_area,
            viewport,
            clip: target.clip,
            sights: &sights,
            at,
            document,
            config,
        };
        if let Some(take) = state.recording.take() {
            path_canvas::show_trail(&stage, &take.trail);
        }
        actions.extend(deed::leading(
            ui,
            &[
                "path.set_point",
                "path.pull",
                "path.shift",
                "path.mark",
                "key.set_easing",
            ],
            |ui| path_canvas::show(ui, &stage, state),
        ));
        // Края одной картинки посреди стены ни к чему не относятся: её размер меняют в инспекторе.
        if wall.is_none() {
            actions.extend(deed::leading(
                ui,
                &["shape.set_frame", "shape.set", "key.set", "physics.grip"],
                |ui| shape_canvas::show(ui, &stage, state),
            ));
            actions.extend(deed::leading(
                ui,
                &["title.set_overflow", "title.set"],
                |ui| title_sides::show(ui, &stage, state),
            ));
        }
        actions.extend(deed::leading(ui, &["clip.set_pivot"], |ui| {
            pivot_canvas::show(ui, &stage, state)
        }));
        actions.extend(deed::leading(ui, &["copies.set", "key.set"], |ui| {
            zones_canvas::show(ui, &stage, state)
        }));
        actions.extend(deed::leading(ui, &["effect.set", "key.set"], |ui| {
            ripple_canvas::show(ui, &stage, state)
        }));
        actions.extend(deed::leading(ui, &["particles.set", "key.set"], |ui| {
            particles_canvas::show(ui, &stage, state)
        }));
        actions.extend(deed::leading(
            ui,
            &[
                "physics.set",
                "physics.grip",
                "physics.toggle_name",
                "key.set",
            ],
            |ui| physics_canvas::show(ui, &stage, state),
        ));
    }
    // Этот интерактивный rect держит pointer capture на всё время drag, даже когда курсор вышел за handle.
    // Показать курсор только для допустимого действия; клик мимо handles и тела не создаёт transform.
    set_cursor_for_hit(
        &response,
        frame_area,
        viewport,
        geometry,
        &evaluated_style,
        state.canvas.mode(),
        &course,
    );
    // Вещь берут там, где нажали. Только что выделенную щелчком начинают вести кадром позже, и рука
    // к этому времени уже ушла: без этого вещь отставала бы от неё на первый рывок.
    if response.is_pointer_button_down_on()
        && state.canvas.gesture().is_none()
        && let Some(pointer) = ui.input(|input| input.pointer.press_origin())
        && let Some(operation) = hit_test(
            frame_area,
            viewport,
            geometry,
            &evaluated_style,
            (state.canvas.mode(), &course),
            pointer,
        )
    {
        // Рука взяла сам клип, а не точку его пути.
        state.return_to_clips();
        let gesture = CanvasGesture {
            clip: target.clip.id(),
            operation,
            start_pointer: viewport.viewport_to_project(pointer),
            start_style: evaluated_style.clone(),
            area: held,
        };
        if state.canvas.begin_gesture(gesture) && state.canvas.mode() == CanvasMode::Transform {
            // Обычный transform drag — отдельная history transaction.
            actions.push(EditorAction::BeginGesture);
        }
    }
    // Каждое update вычисляется от start snapshot, поэтому четыре mouse events не накапливают ошибку.
    if response.dragged()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let settings = guides::settings_for_grab(ui, state);
        let lines = update_drag(document, state, viewport, pointer, settings, &mut actions);
        // Линии идут по кадру, а не по поверхности, на которой лежит клип.
        guides::paint(
            &painter,
            viewport.on_plane(Projection::STILL),
            &lines,
            config,
        );
    }
    let held = state.canvas.gesture().map(|gesture| gesture.operation);
    // Release завершает pointer capture; crop transaction остаётся открытой до явного Apply/Cancel.
    if response.drag_stopped() {
        let was_transform = state.canvas.mode() == CanvasMode::Transform;
        state.canvas.finish_pointer_gesture();
        if was_transform {
            actions.push(EditorAction::CommitGesture);
        }
    }
    pick_canvas::show(ui, &response, &picking, held, state);
    // Возвращаем document actions после полного painter/input pass.
    actions
}

// Находим ровно один выбранный клип, совместимый с overlay и доступный на current playhead.
/// За какой прямоугольник держат клип, пока он не увеличен. У титра это буквы, у группы и графики — их
/// детали, у картинки из файла — она сама, какой бы формы ни была. При обрезке это весь кадр: от его
/// краёв она и отсчитана.
fn held_area(document: &KnownProject<'_>, clip: &Clip, at: Time, mode: CanvasMode) -> LaidArea {
    let frame = document.settings().material_frame();
    let is_graphic = clip.compound().is_some_and(|it| document.is_graphic(it));
    let is_title = clip.text_presentation().is_some();
    let is_picture = mode == CanvasMode::Transform && clip.media_source().is_some();
    let is_tight = is_picture
        || is_title
        || is_graphic
        || clip.is_group()
        || clip.is_force()
        || clip.is_matter();
    let inside = is_tight.then(|| untouched_area(document, clip, at, document.knowledge()));
    inside.flatten().unwrap_or(LaidArea {
        center: MaskVector::ZERO,
        size: MaskVector::new(frame.width() as f32, frame.height() as f32),
    })
}

fn editable_target<'a>(document: &'a Project, state: &UiState) -> Option<EditableTarget<'a>> {
    // Видео выделяется вместе со своим звуком: рамку получает картинка этой пары.
    let selected = document.sole_subject(state.selection().clips())?.id();
    editable_target_by_id(
        document,
        selected,
        document.shown_time(state.player.playhead()),
    )
}

// Рисуем кнопки crop mode вручную в painter-слое с постоянными id и доступными именами.
fn show_crop_controls(
    ui: &mut Ui,
    area: Rect,
    state: &mut UiState,
    croppable: Option<ClipId>,
    config: &AppConfig,
    actions: &mut Vec<EditorAction>,
) {
    // Кнопки прижаты к правому краю полосы: главная — крайняя.
    let last = area.with_min_x(area.right() - CROP_BUTTON_WIDTH);
    let previous = last.translate(Vec2::new(-(CROP_BUTTON_WIDTH + 6.0), 0.0));
    match state.canvas.mode() {
        CanvasMode::Transform => {
            let Some(clip) = croppable else {
                return;
            };
            if overlay_button(ui, last, "Crop", "Enter crop mode", false, config).clicked() {
                // Режим UI меняется сразу, transaction начнёт action owner после текущего frame.
                state.canvas.enter_crop_mode(clip);
                actions.push(EditorAction::BeginGesture);
            }
        }
        CanvasMode::Crop => {
            if overlay_button(ui, previous, "Cancel", "Cancel crop", false, config).clicked() {
                state.canvas.finish_crop_mode();
                actions.push(EditorAction::CancelGesture);
            }
            if overlay_button(ui, last, "Apply", "Apply crop", true, config)
                .leads_to(&["clip.set_look"])
                .clicked()
            {
                state.canvas.finish_crop_mode();
                actions.push(EditorAction::CommitGesture);
            }
        }
    }
}

// Рисуем небольшую кнопочную плашку без stock button и с семантикой accessibility.
pub(super) fn overlay_button(
    ui: &mut Ui,
    rect: Rect,
    label: &str,
    accessible_name: &str,
    accent: bool,
    config: &AppConfig,
) -> egui::Response {
    let response = ui.interact(
        rect,
        ui.make_persistent_id(("preview_overlay_button", accessible_name)),
        Sense::click(),
    );
    let theme = &config.theme;
    let (fill, ink) = match (accent, response.hovered()) {
        (true, _) => (theme.accent, theme.on_accent),
        (false, true) => (theme.surface_hover, theme.text_primary),
        (false, false) => (theme.surface_raised, theme.text_primary),
    };
    ui.painter().rect_filled(rect, SMALL_RADIUS, fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.0),
        ink,
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, accessible_name));
    // Обычно это «Готово» и «Отмена»: они закрывают инструмент, а сделанное уже в документе. Кнопка, которая правит, называет имя сама.
    response.stays_here()
}

/// Имя того, что нарисовано поверх кадра: по нему его находят программа чтения с экрана и тесты.
pub(super) fn overlay_name(response: &egui::Response, name: &str) {
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, name));
}

// Рисуем рамку transform, crop guide и заметную synthetic фигуру, зависящую от того же mapping.
fn draw_overlay(
    painter: &Painter,
    // Bounds preview-area keeps rotation handle usable when fit fills the whole vertical space.
    interaction_rect: Rect,
    viewport: ViewportTransform,
    geometry: ObjectGeometry,
    style: &ClipStyle,
    mode: CanvasMode,
    config: &AppConfig,
) {
    if geometry.grips == Grips::Nothing {
        return;
    }
    let outer = project_polygon(viewport, geometry.outer_corners());
    // Только контур: сама картинка под рамкой должна оставаться видна.
    painter.add(Shape::closed_line(
        outer.clone(),
        Stroke::new(1.5, config.theme.accent),
    ));
    let center = viewport.project_to_viewport(geometry.center);
    match mode {
        CanvasMode::Transform => draw_transform_handles(
            painter,
            interaction_rect,
            &outer,
            center,
            geometry.grips,
            config,
        ),
        CanvasMode::Crop => draw_crop_handles(painter, viewport, geometry, style.crop(), config),
    }
}

// Превращаем project vertices в screen polygon через единственный общий mapping.
fn project_polygon(viewport: ViewportTransform, corners: [ProjectPoint; 4]) -> Vec<Pos2> {
    corners
        .into_iter()
        .map(|point| viewport.project_to_viewport(point))
        .collect()
}

// Рисуем угловые scale handles и rotation handle над настоящей верхней гранью объекта.
fn draw_transform_handles(
    painter: &Painter,
    interaction_rect: Rect,
    outer: &[Pos2],
    center: Pos2,
    grips: Grips,
    config: &AppConfig,
) {
    let corners = outer.iter().filter(|_| grips == Grips::RotationAndScale);
    for corner in corners {
        painter.rect_filled(
            Rect::from_center_size(*corner, Vec2::splat(HANDLE_SIZE)),
            2.0,
            config.theme.overlay_text,
        );
    }
    let top_middle = outer[0].lerp(outer[1], 0.5);
    let rotate = rotation_handle(top_middle, center, interaction_rect);
    painter.line_segment([top_middle, rotate], Stroke::new(1.0, config.theme.accent));
    painter.circle_filled(rotate, HANDLE_SIZE * 0.5, config.theme.accent);
}

// Возвращаем rotation handle внутри интерактивной области даже когда fit оставил нулевой letterbox.
fn rotation_handle(top_middle: Pos2, center: Pos2, interaction_rect: Rect) -> Pos2 {
    // В нормальном случае ручка стоит над верхней гранью повернутого объекта.
    let desired = top_middle + (top_middle - center).normalized() * ROTATION_HANDLE_OFFSET;
    // Если увеличенный кадр упёрся в край preview-area, ручка не должна стать невидимой и недоступной.
    let safe = interaction_rect.shrink(HANDLE_SIZE * 0.5);
    Pos2::new(
        desired.x.clamp(safe.left(), safe.right()),
        desired.y.clamp(safe.top(), safe.bottom()),
    )
}

// Рисуем отдельную crop-рамку и handles: она не похожа на transform-scale handles.
fn draw_crop_handles(
    painter: &Painter,
    viewport: ViewportTransform,
    geometry: ObjectGeometry,
    crop: CropInsets,
    config: &AppConfig,
) {
    let corners = project_polygon(viewport, geometry.crop_corners(crop));
    painter.add(Shape::closed_line(
        corners.clone(),
        Stroke::new(2.0, config.theme.accent),
    ));
    for (from, to) in sides(&corners) {
        let half = (to - from).normalized() * EDGE_HANDLE_LENGTH * 0.5;
        let middle = from.lerp(to, 0.5);
        painter.line_segment(
            [middle - half, middle + half],
            Stroke::new(EDGE_HANDLE_WIDTH, config.theme.accent),
        );
    }
    for corner in corners {
        painter.circle_filled(corner, HANDLE_SIZE * 0.5, config.theme.accent);
    }
}

/// Стороны рамки по кругу от верхней: порядок совпадает с `crop_side_operation`.
fn sides(corners: &[Pos2]) -> impl Iterator<Item = (Pos2, Pos2)> {
    let next = corners.iter().cycle().skip(1);
    corners.iter().copied().zip(next.copied())
}

pub(super) fn distance_to_side(point: Pos2, from: Pos2, to: Pos2) -> f32 {
    let along = to - from;
    let length = along.length_sq();
    if length <= f32::EPSILON {
        return point.distance(from);
    }
    let share = ((point - from).dot(along) / length).clamp(0.0, 1.0);
    point.distance(from + along * share)
}

// Определяем intent pointer-операции, давая handles приоритет над телом объекта.
fn hit_test(
    interaction_rect: Rect,
    viewport: ViewportTransform,
    geometry: ObjectGeometry,
    style: &ClipStyle,
    (mode, course): (CanvasMode, &Course),
    pointer: Pos2,
) -> Option<CanvasOperation> {
    match mode {
        CanvasMode::Transform if geometry.grips == Grips::Nothing => {
            course.is_under(pointer).then_some(CanvasOperation::Move)
        }
        CanvasMode::Transform => {
            let outer = project_polygon(viewport, geometry.outer_corners());
            let center = viewport.project_to_viewport(geometry.center);
            let top_middle = outer[0].lerp(outer[1], 0.5);
            let rotation = rotation_handle(top_middle, center, interaction_rect);
            if Rect::from_center_size(rotation, Vec2::splat(HANDLE_SIZE)).contains(pointer) {
                return Some(CanvasOperation::Rotate);
            }
            let corners = outer
                .iter()
                .filter(|_| geometry.grips == Grips::RotationAndScale);
            for (index, corner) in corners.enumerate() {
                if Rect::from_center_size(*corner, Vec2::splat(HANDLE_SIZE)).contains(pointer) {
                    return Some(scale_operation(index));
                }
            }
            let is_inside = geometry.contains_project_point(viewport.viewport_to_project(pointer));
            if is_inside || course.is_under(pointer) {
                Some(CanvasOperation::Move)
            } else {
                None
            }
        }
        CanvasMode::Crop => {
            let crop = project_polygon(viewport, geometry.crop_corners(style.crop()));
            for (index, corner) in crop.iter().enumerate() {
                if Rect::from_center_size(*corner, Vec2::splat(HANDLE_SIZE)).contains(pointer) {
                    return Some(crop_operation(index));
                }
            }
            // Угол важнее стороны: у него свой прямоугольник захвата, он проверен выше.
            sides(&crop)
                .position(|(from, to)| distance_to_side(pointer, from, to) <= HANDLE_SIZE * 0.5)
                .and_then(crop_side_operation)
        }
    }
}

// Преобразуем номер угла в осмысленные стороны локальных осей transform.
fn scale_operation(index: usize) -> CanvasOperation {
    let (horizontal, vertical) = match index {
        0 => (-1, -1),
        1 => (1, -1),
        2 => (1, 1),
        3 => (-1, 1),
        _ => unreachable!("there are exactly four transform corners"),
    };
    CanvasOperation::Scale {
        horizontal,
        vertical,
    }
}

// Преобразуем номер crop-угла в отдельные изменяемые стороны crop.
fn crop_operation(index: usize) -> CanvasOperation {
    let (horizontal, vertical) = match index {
        0 => (Some(-1), Some(-1)),
        1 => (Some(1), Some(-1)),
        2 => (Some(1), Some(1)),
        3 => (Some(-1), Some(1)),
        _ => unreachable!("there are exactly four crop corners"),
    };
    CanvasOperation::Crop {
        horizontal,
        vertical,
    }
}

/// Сторона рамки двигает только свой край.
const fn crop_side_operation(side: usize) -> Option<CanvasOperation> {
    let (horizontal, vertical) = match side {
        0 => (None, Some(-1)),
        1 => (Some(1), None),
        2 => (None, Some(1)),
        3 => (Some(-1), None),
        _ => return None,
    };
    Some(CanvasOperation::Crop {
        horizontal,
        vertical,
    })
}

// Ставим понятный курсор только над реальной операцией; pointer мимо неё не меняет transform.
fn set_cursor_for_hit(
    response: &egui::Response,
    interaction_rect: Rect,
    viewport: ViewportTransform,
    geometry: ObjectGeometry,
    style: &ClipStyle,
    mode: CanvasMode,
    course: &Course,
) {
    let Some(pointer) = response.hover_pos() else {
        return;
    };
    let way = (mode, course);
    let Some(operation) = hit_test(interaction_rect, viewport, geometry, style, way, pointer)
    else {
        return;
    };
    let cursor = match operation {
        CanvasOperation::Move => CursorIcon::Grab,
        CanvasOperation::Rotate => CursorIcon::Crosshair,
        CanvasOperation::Crop {
            horizontal: Some(_),
            vertical: None,
        } => CursorIcon::ResizeHorizontal,
        CanvasOperation::Crop {
            horizontal: None, ..
        } => CursorIcon::ResizeVertical,
        CanvasOperation::Scale { .. } | CanvasOperation::Crop { .. } => CursorIcon::ResizeNwSe,
    };
    response.ctx.set_cursor_icon(cursor);
}

// Считаем очередной document target style и отправляем команду только при настоящем изменении.
fn update_drag(
    document: &KnownProject<'_>,
    state: &mut UiState,
    viewport: ViewportTransform,
    pointer: Pos2,
    snap: FrameSnapSettings,
    actions: &mut Vec<EditorAction>,
) -> Vec<GuideLine> {
    // Копируем snapshot: дальше UI можно изменять без заимствования canvas-state.
    let Some(gesture) = state.canvas.gesture().cloned() else {
        return Vec::new();
    };
    // Объект мог быть удалён, скрыт, заблокирован или перестать быть активным после начала capture.
    let Some(target) = editable_target_by_id(
        document,
        gesture.clip,
        document.shown_time(state.player.playhead()),
    ) else {
        state.canvas.finish_pointer_gesture();
        return Vec::new();
    };
    // Crop operation нельзя применить к text/audio даже при устаревшем UI snapshot.
    if matches!(gesture.operation, CanvasOperation::Crop { .. }) && !target.crop_supported {
        state.canvas.finish_pointer_gesture();
        return Vec::new();
    }
    // Все вычисления идут от start style и origin pointer в системе проекта.
    let current_pointer = viewport.viewport_to_project(pointer);
    let mut next_style = style_after_drag(
        &gesture.start_style,
        gesture.area,
        gesture.operation,
        gesture.start_pointer,
        current_pointer,
    );
    let lines = if gesture.operation == CanvasOperation::Move {
        {
            let at = document.shown_time(state.player.playhead());
            let guides = Guides::collect(document, Some(gesture.clip), at, viewport, snap);
            guides.map_or_else(Vec::new, |guides| {
                guides.place_clip(document, target.clip, at, &mut next_style)
            })
        }
    } else {
        Vec::new()
    };
    // Неподвижный указатель и clamp crop не создают лишнего document revision. Активные
    // дорожки получают keyframe в playhead, остальные поля остаются постоянным ClipStyle.
    actions.extend(
        commands_for_shown_look(
            target.clip,
            &document.sights_of(target.clip.id(), document.knowledge()),
            EditMoment::new(document, document.shown_time(state.player.playhead()))
                .bending(state.canvas.new_point_bend),
            &next_style,
        )
        .into_iter()
        .map(EditorAction::Command),
    );
    lines
}

// Проверяем доступность адресного клипа без зависимости от current selection.
fn editable_target_by_id(
    document: &Project,
    clip: ClipId,
    playhead: Time,
) -> Option<EditableTarget<'_>> {
    // У слоя нет ни места, ни размера: двигать в кадре нечего.
    let clip = clip_in_sight(document, clip, playhead)?;
    // И у вещества, которое взяло чужую форму, своего места нет.
    let clip = (!clip.is_adjustment() && !clip.takes_form()).then_some(clip)?;
    Some(EditableTarget {
        // Обрезать можно только видео: у титра и облака частиц своих краёв нет.
        crop_supported: clip.has_material()
            && clip.simulation().is_none()
            && !clip.is_matter()
            && clip.stream() == MediaKind::Video
            && !clip.compound().is_some_and(|it| document.is_graphic(it)),
        clip,
    })
}

/// Клип, который сейчас в кадре и открыт для правки: дорожка видна, не заперта и рисует картинку.
pub(super) fn clip_in_sight(document: &Project, clip: ClipId, playhead: Time) -> Option<&Clip> {
    let mut tracks = document.tracks().iter();
    let track = tracks.find(|track| track.clip(clip).is_some())?;
    let clip = track.clip(clip)?;
    (is_open(track) && clip.timeline().contains(playhead)).then_some(clip)
}

/// Все такие клипы, верхний первым. Дорожка находит их по времени сама: монтаж бывает в тысячи клипов, а под указателем это спрашивают каждый кадр.
pub(super) fn clips_in_sight(document: &Project, playhead: Time) -> impl Iterator<Item = &Clip> {
    let tracks = document.tracks().iter().filter(|track| is_open(track));
    tracks.flat_map(move |track| {
        let near = track.clip_indices_in_window(playhead, playhead);
        let near = near.map(|place| &track.clips()[place]);
        let mut seen: Vec<&Clip> = near
            .filter(|clip| clip.timeline().contains(playhead))
            .collect();
        // На одной дорожке слоёв позже начавшийся клип лежит выше.
        seen.reverse();
        seen
    })
}

/// Видна ли дорожка, не заперта ли и рисует ли картинку.
fn is_open(track: &Track) -> bool {
    let draws = matches!(track.kind(), TrackKind::Video | TrackKind::Text);
    track.visible() && !track.locked() && draws
}

/// Короче этой доли половины кадра плечо от точки вращения до угла масштаб уже не меряет: малое
/// движение руки меняло бы размер в разы.
const MEASURABLE_ARM: f32 = 0.2;

/// Стрелка от точки вращения клипа к указателю.
fn from_pivot(style: &ClipStyle, pointer: ProjectPoint) -> MaskVector {
    MaskVector::new(pointer.x, pointer.y).minus(style.pivot_place())
}

// Применяем одну pointer-операцию к start style в координатах проекта.
fn style_after_drag(
    start: &ClipStyle,
    area: LaidArea,
    operation: CanvasOperation,
    start_pointer: ProjectPoint,
    current_pointer: ProjectPoint,
) -> ClipStyle {
    let mut next = start.clone();
    match operation {
        CanvasOperation::Move => {
            next.pos_x += current_pointer.x - start_pointer.x;
            next.pos_y += current_pointer.y - start_pointer.y;
        }
        CanvasOperation::Scale {
            horizontal,
            vertical,
        } => {
            // Клип растёт от своей точки вращения: сама она стоит, а угол идёт за рукой.
            let reach = from_pivot(start, current_pointer).turned(-start.rotation);
            let half = area.size.times(0.5);
            let corner = MaskVector::new(
                area.center.x + f32::from(horizontal) * half.x - start.pivot.x,
                area.center.y + f32::from(vertical) * half.y - start.pivot.y,
            );
            // Когда точка стоит почти на самой стороне, по этой оси масштаб уже не измерить.
            let along = |reach: f32, corner: f32, half: f32| {
                (corner.abs() >= half * MEASURABLE_ARM).then(|| (reach / corner).abs() * 100.0)
            };
            let width_scale = along(reach.x, corner.x, half.x);
            let height_scale = along(reach.y, corner.y, half.y);
            if start.uniform_scale {
                // Uniform scale берёт общую величину, поэтому угловой drag сохраняет пропорции.
                let axes = [width_scale, height_scale].into_iter().flatten();
                if let Some(uniform) = axes.reduce(f32::max) {
                    next.set_scale_axes(uniform, uniform);
                }
            } else {
                // В независимом режиме обе оси следуют локальной геометрии, а не screen axes.
                next.set_scale_axes(
                    width_scale.unwrap_or(start.scale_x()),
                    height_scale.unwrap_or(start.scale_y()),
                );
            }
        }
        CanvasOperation::Rotate => {
            let angle = |pointer| {
                let arm = from_pivot(start, pointer);
                arm.y.atan2(arm.x)
            };
            let delta = angle(current_pointer) - angle(start_pointer);
            next.rotation = start.rotation + delta.to_degrees();
        }
        CanvasOperation::Crop {
            horizontal,
            vertical,
        } => {
            let geometry = ObjectGeometry::of_area(start, area);
            let local = geometry.project_to_local(current_pointer);
            let mut crop = start.crop();
            let width = geometry.half_size.x * 2.0;
            let height = geometry.half_size.y * 2.0;
            match horizontal {
                Some(-1) => {
                    let inset = (local.x + geometry.half_size.x) / width;
                    crop = crop.with_edge(CropEdge::Left, inset);
                }
                Some(1) => {
                    let inset = (geometry.half_size.x - local.x) / width;
                    crop = crop.with_edge(CropEdge::Right, inset);
                }
                None => {}
                Some(_) => unreachable!("crop sides are signed unit values"),
            }
            match vertical {
                Some(-1) => {
                    let inset = (local.y + geometry.half_size.y) / height;
                    crop = crop.with_edge(CropEdge::Top, inset);
                }
                Some(1) => {
                    let inset = (geometry.half_size.y - local.y) / height;
                    crop = crop.with_edge(CropEdge::Bottom, inset);
                }
                None => {}
                Some(_) => unreachable!("crop sides are signed unit values"),
            }
            next.set_crop(crop);
        }
    }
    next
}

// Проверки mapping и gesture-math не требуют окна: они покрывают разные aspect/zoom без магических offsets.
#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32) -> FrameSize {
        FrameSize::new(width, height).expect("test project frame is valid")
    }

    /// Весь кадр: за него держат видео.
    fn whole() -> LaidArea {
        LaidArea {
            center: MaskVector::ZERO,
            size: MaskVector::new(1920.0, 1080.0),
        }
    }

    #[test]
    fn project_viewport_round_trip_survives_fit_and_zoom_for_landscape_and_portrait() {
        for (rect, size) in [
            (
                Rect::from_min_size(Pos2::new(40.0, 30.0), Vec2::new(960.0, 540.0)),
                frame(1920, 1080),
            ),
            (
                Rect::from_min_size(Pos2::new(320.0, -120.0), Vec2::new(486.0, 864.0)),
                frame(1080, 1920),
            ),
        ] {
            let mapping = ViewportTransform::new(rect, size);
            let project = ProjectPoint {
                x: 137.25,
                y: -222.5,
            };
            let restored = mapping.viewport_to_project(mapping.project_to_viewport(project));
            assert!((restored.x - project.x).abs() < 0.001);
            assert!((restored.y - project.y).abs() < 0.001);
            // На наклонённой плоскости та же точка стоит в другом месте экрана и тоже находится.
            let away = Projection::from_rows([
                [0.8, 0.1, 30.0],
                [0.0, 0.9, -20.0],
                [0.0004, -0.0002, 1.0],
            ]);
            let laid = mapping.on_plane(away);
            let shown = laid.project_to_viewport(project);
            assert!(shown.distance(mapping.project_to_viewport(project)) > 5.0);
            let restored = laid.viewport_to_project(shown);
            assert!((restored.x - project.x).abs() < 0.01);
            assert!((restored.y - project.y).abs() < 0.01);
        }
    }

    #[test]
    fn uniform_scale_keeps_both_axes_equal_while_independent_scale_does_not() {
        let source = ClipStyle::default();
        let next = style_after_drag(
            &source,
            whole(),
            CanvasOperation::Scale {
                horizontal: 1,
                vertical: 1,
            },
            ProjectPoint { x: 960.0, y: 540.0 },
            ProjectPoint {
                x: 1_440.0,
                y: 600.0,
            },
        );
        assert_eq!(next.scale_x(), next.scale_y());
        let mut independent = ClipStyle::default();
        independent.set_uniform_scale(false);
        let next = style_after_drag(
            &independent,
            whole(),
            CanvasOperation::Scale {
                horizontal: 1,
                vertical: 1,
            },
            ProjectPoint { x: 960.0, y: 540.0 },
            ProjectPoint {
                x: 1_440.0,
                y: 400.0,
            },
        );
        assert_ne!(next.scale_x(), next.scale_y());
    }

    #[test]
    fn clicking_outside_handles_and_body_has_no_operation() {
        let mapping = ViewportTransform::new(
            Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 540.0)),
            frame(1920, 1080),
        );
        let style = ClipStyle::default();
        let geometry = ObjectGeometry::from_style(&style, frame(1920, 1080));
        assert_eq!(
            hit_test(
                Rect::from_min_size(Pos2::ZERO, Vec2::new(960.0, 540.0)),
                mapping,
                geometry,
                &style,
                (CanvasMode::Transform, &Course::default()),
                Pos2::new(1_100.0, 700.0),
            ),
            None
        );
    }

    #[test]
    fn crop_drag_changes_only_crop_without_touching_timeline_or_transform_position() {
        let source = ClipStyle::default();
        let next = style_after_drag(
            &source,
            whole(),
            CanvasOperation::Crop {
                horizontal: Some(-1),
                vertical: None,
            },
            ProjectPoint { x: -960.0, y: 0.0 },
            ProjectPoint { x: -480.0, y: 0.0 },
        );
        assert_eq!(next.pos_x, source.pos_x);
        assert!(next.crop().left() > 0.0);
    }
}
