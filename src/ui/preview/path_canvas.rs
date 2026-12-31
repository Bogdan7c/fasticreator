//! Путь клипа поверх кадра: линия, точки и усы.
//!
//! Линия показывает, где клип пройдёт, а точки на ней — с какой скоростью: по одной на кадр.
//! Усы видны только у выбранной точки, иначе кадр утонул бы в ручках. Правка возвращается
//! командами, сам документ здесь не меняется.
use super::canvas::{ViewportTransform, overlay_name};
use crate::model::knowledge::KnownProject;
use crate::widgets::clicks::Clicks as _;
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        keyframe::{KeyframeParameter, MotionPath, OtherWhisker, PathPoint, Whisker},
        mask::MaskVector,
        project::{Clip, ClipSights, PathEdit, Project},
        time::Time,
    },
    state::{
        UiState,
        canvas::{PathGrip, PathHold, ProjectPoint},
        key_desk::KeyframeSelection,
        last_choice::{LastChoice, Placed},
    },
    ui::key_menu::{KeyMenu, MenuButton},
    widgets::diamond::{DiamondFill, paint_diamond},
};
use egui::{
    CursorIcon, Id, Painter, PointerButton, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2,
};

/// Во сколько прямых рисуется один отрезок: на глаз это уже кривая.
const CURVE_STEPS: u16 = 32;
/// Тёмная подложка: светлая линия видна и на светлом кадре.
const SHADE: f32 = 0.55;
/// Толщина следа, который рука оставляет во время записи.
const TRAIL_WIDTH: f32 = 2.0;
/// Доля пути до соседа, на которой ждёт ус, если точка его ещё не получила.
const WAITING_WHISKER: f32 = 1.0 / 3.0;
const LINE_HINT: &str = "Double click: add a point\nShift-drag: move the whole path";
/// Больше точек-кадров на экране уже сливаются в кашу, сколько бы места между ними ни было.
const MOST_DOTS: i64 = 2_000;

/// Всё, что нужно, чтобы перевести место клипа на экран и обратно.
pub(super) struct Stage<'a> {
    pub(super) painter: &'a Painter,
    /// Видимая часть просмотра.
    pub(super) area: Rect,
    /// Уже на той плоскости, где лежит клип.
    pub(super) viewport: ViewportTransform,
    pub(super) clip: &'a Clip,
    pub(super) sights: &'a ClipSights,
    pub(super) at: Time,
    pub(super) document: &'a KnownProject<'a>,
    pub(super) config: &'a AppConfig,
}

impl Stage<'_> {
    /// Где на экране точка вращения клипа, когда его место — `place`. Клип, который едет за
    /// предметом, показан там, где предмет сейчас.
    fn screen_of(&self, place: MaskVector) -> Pos2 {
        let mut style = self.clip.evaluated_style_at(self.at);
        (style.pos_x, style.pos_y) = (place.x, place.y);
        let on_frame = self
            .clip
            .show_knobs(style, self.at, self.sights)
            .pivot_place();
        self.viewport.project_to_viewport(ProjectPoint {
            x: on_frame.x,
            y: on_frame.y,
        })
    }

    /// И обратно: какое место поставит точку вращения под указатель.
    fn place_under(&self, pointer: Pos2) -> MaskVector {
        let ProjectPoint { x, y } = self.viewport.viewport_to_project(pointer);
        let mut shown = self.clip.shown_style_at(self.at, self.sights);
        shown.put_pivot(MaskVector::new(x, y));
        let own = self.clip.knobs_for_shown(&shown, self.at, self.sights);
        MaskVector::new(own.pos_x, own.pos_y)
    }

    pub(super) fn command(&self, command: EditorCommand) -> EditorAction {
        EditorAction::Command(command)
    }

    fn edit(&self, edit: PathEdit) -> EditorAction {
        self.command(EditorCommand::EditClipPath {
            clip: self.clip.id(),
            edit,
        })
    }
}

/// Рисует путь и отдаёт правки. Во время показа его нет: он закрывал бы картинку.
pub(super) fn show(ui: &mut Ui, stage: &Stage<'_>, state: &mut UiState) -> Vec<EditorAction> {
    let path = stage.clip.keyframes().path();
    if path.track().keys().len() < 2 || state.player.is_playing() {
        return Vec::new();
    }
    let selected = selected_point(stage.clip, state);
    draw_line(stage, path);
    let mut actions = Vec::new();
    // Кто зарегистрирован позже, тот под указателем первый: ус важнее точки, точка важнее линии.
    line(ui, stage, path, state, &mut actions);
    points(ui, stage, path, selected, state, &mut actions);
    if let Some(at) = selected {
        // Подсвечена одна точка: стереть вместе с ней другие ключи нельзя.
        if state.timeline.keys.selected().len() == 1 {
            state.see(LastChoice::Keys);
        }
        whiskers(ui, stage, path, at, state, &mut actions);
    }
    actions
}

/// След руки, пока движение записывают.
pub(super) fn show_trail(stage: &Stage<'_>, trail: &[MaskVector]) {
    let points = trail.iter().map(|place| stage.screen_of(*place)).collect();
    let stroke = Stroke::new(TRAIL_WIDTH, stage.config.theme.accent);
    stage.painter.add(Shape::line(points, stroke));
}

fn line_id(ui: &Ui, clip: ClipId) -> Id {
    ui.make_persistent_id(("motion-path-line", clip.value()))
}

fn point_id(ui: &Ui, clip: ClipId, at: Time) -> Id {
    ui.make_persistent_id(("motion-path-point", clip.value(), at.ticks()))
}

/// Стоит ли указатель на линии или точке пути выделенного клипа. Отвечает разметка прошлого
/// кадра: щелчок пришёлся по ней.
pub(super) fn is_under_hand(ui: &Ui, state: &UiState, document: &Project) -> bool {
    let Some(clip) = document.sole_subject(state.selection().clips()) else {
        return false;
    };
    let keys = clip.keyframes().path().track().keys().iter();
    let points = keys.map(|key| point_id(ui, clip.id(), key.at));
    let mut parts = points.chain([line_id(ui, clip.id())]);
    parts.any(|id| {
        let part = ui.ctx().read_response(id);
        part.is_some_and(|part| part.contains_pointer())
    })
}

/// Выбранная точка пути: на кадре и на дорожке ключей она одна и та же.
fn selected_point(clip: &Clip, state: &UiState) -> Option<Time> {
    let selection = state.timeline.keys.last_selected()?;
    let is_own = selection.clip == clip.id() && selection.parameter == KeyframeParameter::Position;
    let is_there = clip
        .keyframes()
        .path()
        .track()
        .key_at(selection.at)
        .is_some();
    (is_own && is_there).then_some(selection.at)
}

fn draw_line(stage: &Stage<'_>, path: &MotionPath) {
    let theme = &stage.config.theme;
    let look = &stage.config.layout.motion_path;
    for span in path.spans() {
        let steps = if span.is_line() { 1 } else { CURVE_STEPS };
        let points: Vec<Pos2> = (0..=steps)
            .map(|step| stage.screen_of(span.at(f32::from(step) / f32::from(steps))))
            .collect();
        let shade = theme.overlay_bg.gamma_multiply(SHADE);
        let wide = look.line_width + 2.0;
        stage
            .painter
            .add(Shape::line(points.clone(), Stroke::new(wide, shade)));
        stage.painter.add(Shape::line(
            points,
            Stroke::new(look.line_width, theme.accent),
        ));
    }
    for dot in frame_dots(stage, path) {
        stage
            .painter
            .circle_filled(dot, look.frame_dot_radius, theme.overlay_text);
    }
}

/// Где клип стоит в каждом кадре. Пусто, если точки сольются: тогда скорость по ним не видна.
fn frame_dots(stage: &Stage<'_>, path: &MotionPath) -> Vec<Pos2> {
    let keys = path.track().keys();
    let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
        return Vec::new();
    };
    let frame = stage
        .document
        .settings()
        .frame_rate()
        .frame_duration()
        .ticks()
        .max(1);
    let count = (last.at.ticks() - first.at.ticks()) / frame;
    let length: f32 = path
        .spans()
        .map(|span| {
            stage
                .screen_of(span.at(0.0))
                .distance(stage.screen_of(span.at(1.0)))
        })
        .sum();
    let is_dense = length < count as f32 * stage.config.layout.motion_path.frame_dot_gap;
    if count > MOST_DOTS || is_dense {
        return Vec::new();
    }
    let place_at = |step: i64| {
        let at = Time::from_ticks(first.at.ticks() + step * frame);
        stage
            .clip
            .parameter_at(KeyframeParameter::Position, stage.clip.key_on_timeline(at))
    };
    (1..count)
        .filter_map(|step| match place_at(step)?.vector()? {
            &[x, y] => Some(stage.screen_of(MaskVector::new(x, y))),
            _ => None,
        })
        .collect()
}

/// Где линия под указателем и в какой момент клип там проходит. `None` — рука далеко.
fn under_pointer(stage: &Stage<'_>, path: &MotionPath, pointer: Pos2) -> Option<Time> {
    let reach = stage.config.layout.motion_path.line_reach;
    let keys = path.track().keys();
    let mut nearest: Option<(f32, Time)> = None;
    for pair in keys.windows(2) {
        let length = pair[1].at.ticks() - pair[0].at.ticks();
        let places = (0..=CURVE_STEPS).filter_map(|step| {
            let passed = length * i64::from(step) / i64::from(CURVE_STEPS);
            let at = Time::from_ticks(pair[0].at.ticks() + passed);
            let on_timeline = stage.clip.key_on_timeline(at);
            let place = stage
                .clip
                .parameter_at(KeyframeParameter::Position, on_timeline)?;
            let &[x, y] = place.vector()? else {
                return None;
            };
            Some((at, stage.screen_of(MaskVector::new(x, y))))
        });
        let places: Vec<_> = places.collect();
        for step in places.windows(2) {
            let ((from, start), (to, end)) = (step[0], step[1]);
            let along = end - start;
            let share = if along.length_sq() > f32::EPSILON {
                ((pointer - start).dot(along) / along.length_sq()).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let distance = pointer.distance(start + along * share);
            if distance <= reach && nearest.is_none_or(|(known, _)| distance < known) {
                let between = (to.ticks() - from.ticks()) as f32 * share;
                let at = Time::from_ticks(from.ticks() + between.round() as i64);
                nearest = Some((distance, at));
            }
        }
    }
    nearest.map(|(_, at)| at)
}

/// Сама линия: двойной щелчок ставит точку, правая кнопка — меню, с Shift едет весь путь.
///
/// Без Shift линию не потянуть: она всегда проходит через сам клип, и вместо него рука увозила бы
/// весь путь.
fn line(
    ui: &mut Ui,
    stage: &Stage<'_>,
    path: &MotionPath,
    state: &mut UiState,
    actions: &mut Vec<EditorAction>,
) {
    let id = line_id(ui, stage.clip.id());
    let pointer = ui.ctx().pointer_latest_pos();
    let is_held = held(stage, state, PathHold::Line).is_some();
    let menu_at: Option<Time> = ui.data(|memory| memory.get_temp(id));
    let hovered = pointer.and_then(|pointer| under_pointer(stage, path, pointer));
    // Область захвата идёт за указателем: у самой кривой прямоугольника нет.
    let place = match pointer.filter(|_| hovered.is_some() || is_held) {
        Some(pointer) => Rect::from_center_size(pointer, Vec2::splat(2.0)),
        None => Rect::from_min_size(stage.area.min, Vec2::ZERO),
    };
    let takes_all = is_held || ui.input(|input| input.modifiers.shift);
    let sense = if takes_all {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let response = ui.interact(place, id, sense);
    overlay_name(&response, "Motion path");
    if is_held || (response.hovered() && takes_all) {
        ui.ctx().set_cursor_icon(CursorIcon::Move);
    }
    let response = response.on_hover_text(LINE_HINT);
    if let Some(at) = hovered.filter(|_| response.secondary_clicked()) {
        ui.data_mut(|memory| memory.insert_temp(id, at));
    }
    let playhead = state.player.playhead();
    let menu = menu_at
        .and_then(|at| KeyMenu::of_key(stage.clip, KeyframeParameter::Position, at, playhead));
    if let Some(menu) = menu.or_else(|| {
        KeyMenu::of_key(
            stage.clip,
            KeyframeParameter::Position,
            Time::ZERO,
            playhead,
        )
    }) {
        let menu = menu.with_curves(Some(&state.curves));
        menu.show(&response, MenuButton::Secondary, stage.config, actions);
    }
    if let Some(at) = hovered.filter(|_| response.was_double_clicked_by(PointerButton::Primary)) {
        let rate = stage.document.settings().frame_rate();
        let whole = rate.nearest_frame_start(stage.clip.key_on_timeline(at));
        let at = stage.clip.local_time(whole);
        actions.push(stage.edit(PathEdit::Mark { at }));
        state.place(Placed::Key(key_of(stage, at)));
        return;
    }
    drag(ui, stage, state, &response, PathHold::Line, actions);
}

fn points(
    ui: &mut Ui,
    stage: &Stage<'_>,
    path: &MotionPath,
    selected: Option<Time>,
    state: &mut UiState,
    actions: &mut Vec<EditorAction>,
) {
    let theme = &stage.config.theme;
    let reach = stage.config.layout.motion_path.point_reach;
    let playhead = state.player.playhead();
    let now = stage.clip.local_time(stage.at);
    let style = stage.clip.evaluated_style_at(stage.at);
    let standing = stage.screen_of(MaskVector::new(style.pos_x, style.pos_y));
    for (index, key) in path.track().keys().iter().enumerate() {
        let center = stage.screen_of(key.value.place());
        let id = point_id(ui, stage.clip.id(), key.at);
        let place = Rect::from_center_size(center, Vec2::splat(reach * 2.0));
        // Клип сейчас стоит на точке другого момента: рука берёт его, а не прошлое место.
        let is_covered = key.at != now && center.distance(standing) <= reach;
        let sense = if is_covered {
            Sense::click()
        } else {
            Sense::click_and_drag()
        };
        let response = ui.interact(place, id, sense);
        let seconds = key.at.as_secs_f64();
        overlay_name(
            &response,
            &format!("Path point {} at {seconds:.2} s", index + 1),
        );
        let color = if selected == Some(key.at) || response.hovered() {
            theme.accent
        } else {
            theme.overlay_text
        };
        stage
            .painter
            .circle_filled(center, reach * 0.5, theme.overlay_bg.gamma_multiply(SHADE));
        paint_diamond(stage.painter, center, color, DiamondFill::Solid);
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        if response.clicked() || response.secondary_clicked() || response.drag_started() {
            select(stage, state, key.at);
        }
        if let Some(menu) =
            KeyMenu::of_key(stage.clip, KeyframeParameter::Position, key.at, playhead)
        {
            let menu = menu.with_curves(Some(&state.curves));
            menu.show(&response, MenuButton::Secondary, stage.config, actions);
        }
        drag(
            ui,
            stage,
            state,
            &response,
            PathHold::Point(key.at),
            actions,
        );
    }
}

/// Усы выбранной точки. У прямого отрезка своего уса нет: он ждёт на линии, и стоит его потянуть,
/// как путь согнётся.
fn whiskers(
    ui: &mut Ui,
    stage: &Stage<'_>,
    path: &MotionPath,
    at: Time,
    state: &mut UiState,
    actions: &mut Vec<EditorAction>,
) {
    let track = path.track();
    let Some(key) = track.key_at(at) else {
        return;
    };
    let (theme, look) = (&stage.config.theme, &stage.config.layout.motion_path);
    let center = stage.screen_of(key.value.place());
    for (side, neighbour) in [
        (Whisker::Arriving, track.previous(at)),
        (Whisker::Leaving, track.next(at)),
    ] {
        let Some(neighbour) = neighbour else {
            continue;
        };
        let tip = shown_whisker(&key.value, &neighbour.value, side);
        if tip == MaskVector::ZERO {
            // Соседняя точка стоит здесь же: между ними клип ждёт, и гнуть нечего.
            continue;
        }
        let end = stage.screen_of(key.value.place().plus(tip));
        let id = ui.make_persistent_id(("motion-path-whisker", stage.clip.id().value(), side));
        let place = Rect::from_center_size(end, Vec2::splat(look.point_reach * 2.0));
        let response = ui.interact(place, id, Sense::drag());
        overlay_name(
            &response,
            match side {
                Whisker::Arriving => "Path handle before the point",
                Whisker::Leaving => "Path handle after the point",
            },
        );
        let stroke = Stroke::new(1.0, theme.overlay_text);
        stage.painter.line_segment([center, end], stroke);
        let color = if response.hovered() {
            theme.accent
        } else {
            theme.overlay_text
        };
        stage.painter.circle_filled(
            end,
            look.whisker_radius + 1.0,
            theme.overlay_bg.gamma_multiply(SHADE),
        );
        stage.painter.circle_filled(end, look.whisker_radius, color);
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        drag(
            ui,
            stage,
            state,
            &response,
            PathHold::Whisker(at, side),
            actions,
        );
    }
}

fn shown_whisker(point: &PathPoint, neighbour: &PathPoint, side: Whisker) -> MaskVector {
    let own = point.whisker(side);
    if own != MaskVector::ZERO {
        return own;
    }
    neighbour
        .place()
        .minus(point.place())
        .times(WAITING_WHISKER)
}

fn select(stage: &Stage<'_>, state: &mut UiState, at: Time) {
    state.choose_keys(vec![key_of(stage, at)]);
}

fn key_of(stage: &Stage<'_>, at: Time) -> KeyframeSelection {
    KeyframeSelection {
        clip: stage.clip.id(),
        parameter: KeyframeParameter::Position,
        at,
    }
}

fn held(stage: &Stage<'_>, state: &UiState, hold: PathHold) -> Option<PathGrip> {
    let grip = state.canvas.path_grip()?;
    (grip.clip == stage.clip.id() && grip.hold == hold).then_some(grip)
}

/// Ведёт то, что держат, вслед за указателем. Весь жест — одна запись истории.
fn drag(
    ui: &Ui,
    stage: &Stage<'_>,
    state: &mut UiState,
    response: &Response,
    hold: PathHold,
    actions: &mut Vec<EditorAction>,
) {
    let path = stage.clip.keyframes().path();
    let place_of = |hold| match hold {
        PathHold::Point(at) => path.track().key_at(at).map(|key| key.value.place()),
        PathHold::Whisker(at, side) => {
            let track = path.track();
            let neighbour = match side {
                Whisker::Arriving => track.previous(at),
                Whisker::Leaving => track.next(at),
            };
            let point = track.key_at(at)?.value;
            let tip = shown_whisker(&point, &neighbour?.value, side);
            Some(point.place().plus(tip))
        }
        PathHold::Line | PathHold::Pivot => None,
    };
    if response.drag_started_by(PointerButton::Primary)
        && let Some(pressed) = ui.input(|input| input.pointer.press_origin())
    {
        let pressed = stage.place_under(pressed);
        let offset = place_of(hold).map_or(pressed, |place| place.minus(pressed));
        state.canvas.hold_path(PathGrip {
            clip: stage.clip.id(),
            hold,
            offset,
        });
        actions.push(EditorAction::BeginGesture);
    }
    let Some(grip) = held(stage, state, hold) else {
        return;
    };
    if let Some(pointer) = response
        .interact_pointer_pos()
        .filter(|_| response.dragged())
    {
        let pointer = stage.place_under(pointer);
        let place = pointer.plus(grip.offset);
        match hold {
            PathHold::Point(at) if place_of(hold) != Some(place) => {
                actions.push(stage.command(EditorCommand::SetClipPathPoint {
                    clip: stage.clip.id(),
                    at,
                    place,
                    bend: state.canvas.new_point_bend,
                }));
            }
            PathHold::Whisker(at, side) if place_of(hold) != Some(place) => {
                let Some(point) = place_of(PathHold::Point(at)) else {
                    return;
                };
                let is_parted = ui.input(|input| input.modifiers.alt);
                actions.push(stage.edit(PathEdit::Pull {
                    at,
                    side,
                    tip: place.minus(point),
                    other: if is_parted {
                        OtherWhisker::Stays
                    } else {
                        OtherWhisker::Follows
                    },
                }));
            }
            PathHold::Line => {
                let by = pointer.minus(grip.offset);
                if by != MaskVector::ZERO {
                    actions.push(stage.edit(PathEdit::Shift { by }));
                    state.canvas.hold_path(PathGrip {
                        offset: pointer,
                        ..grip
                    });
                }
            }
            PathHold::Point(_) | PathHold::Whisker(..) | PathHold::Pivot => {}
        }
    }
    if response.drag_stopped() {
        state.canvas.release_path();
        actions.push(EditorAction::CommitGesture);
    }
}
