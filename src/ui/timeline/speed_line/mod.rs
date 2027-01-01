//! Линия скорости поверх клипа.
//!
//! Чем выше линия, тем быстрее. Участок тянут вверх и вниз, точку между участками — вбок, а
//! две ручки у точки раздвигают переход: далеко друг от друга — плавно, вместе — рывок.
//! Модуль рисует и принимает мышь; саму кривую считает `editor::speed_edit`.

mod menu;
mod paint;

use super::TimelineAction;
use super::clips::ClipsContext;
use super::gesture::hold_clip;
use super::grab::edge_grab_width;
use crate::editor::speed_edit::{
    GripShift, RampSide, SpeedGrip, dragged_curve, set_speed, with_point_shown_at,
};
use crate::editor::{EditorAction, EditorCommand};
use crate::model::{
    project::{Clip, GapPolicy, LinkPolicy, Project, Speed},
    speed_curve::SpeedCurve,
    time::Time,
};
use crate::state::{UiState, speed_line::SpeedDrag};
use crate::widgets::clicks::Clicks as _;
use crate::widgets::clip::clip_body;
use crate::widgets::deed::LeadsTo as _;
use egui::{CursorIcon, Id, Pos2, Rangef, Rect, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType};

/// Линия не прижимается к самому краю клипа.
const LEVEL_MARGIN: f32 = 4.0;
/// Столько точек экрана рука проходит на десятикратную разницу скоростей. Сама линия ниже:
/// на высоте дорожки одна точка меняла бы скорость сразу на десятую часть.
const TENFOLD_TRAVEL: f32 = 140.0;
/// Насколько мимо линии можно попасть.
const LINE_REACH: f32 = 7.0;
const GRIP_SIZE: Vec2 = Vec2::new(11.0, 16.0);
/// Сведённые вместе ручки стоят рядом с точкой, а не под ней.
const RAMP_GRIP_DISTANCE: f32 = 9.0;
/// На более узком клипе линию только видно.
const MIN_CLIP_WIDTH: f32 = 28.0;

/// Показывает линию и отдаёт правки, которые сделала рука.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ClipsContext<'_>,
    state: &mut UiState,
    clip: &Clip,
    (chip, locked): (Rect, bool),
    actions: &mut Vec<TimelineAction>,
) {
    if !clip.changes_speed() || drawn_on_picture(ctx, clip) {
        return;
    }
    let line = SpeedLineView {
        ctx,
        clip,
        body: clip_body(chip),
        top_level: top_level(clip.speed()),
    };
    let held = |state: &UiState| {
        let drag = state.timeline.speed_line.drag();
        drag.filter(|drag| drag.clip == clip.id())
    };
    let mut active = held(state).map(|drag| drag.grip);
    if !locked && (chip.width() >= MIN_CLIP_WIDTH || active.is_some()) {
        for grip in line.grips() {
            let place = line.place_of(grip).intersect(ctx.frame.clips());
            let in_hand = held(state).is_some_and(|drag| drag.grip == grip);
            // Ручку под рукой обслуживаем и за краем вида: иначе протяжка замерла бы.
            if !place.is_positive() && !in_hand {
                continue;
            }
            let id = Id::new(("timeline_speed", clip.id(), grip));
            let response = ui.interact(place, id, Sense::click_and_drag());
            line.serve(ui, state, grip, &response, actions);
            if active.is_none() && response.hovered() {
                active = Some(grip);
            }
            line.explain(grip, response);
        }
    }
    let painter = ui
        .painter()
        .with_clip_rect(chip.intersect(ctx.frame.clips()));
    paint::paint(&painter, &line, active);
}

/// Звук, который идёт шаг в шаг со своей картинкой, второй линии не показывает: она одна на
/// двоих. Но если звук длиннее картинки, точки на его хвосте достать можно только с него.
fn drawn_on_picture(ctx: &ClipsContext<'_>, clip: &Clip) -> bool {
    let picture = links(ctx)
        .keeps_partners()
        .then(|| ctx.document.picture_of(clip));
    picture.flatten().is_some_and(|picture| {
        let (heard, seen) = (clip.source_range(), picture.source_range());
        seen.start() <= heard.start() && heard.end() <= seen.end()
    })
}

fn links(ctx: &ClipsContext<'_>) -> LinkPolicy {
    LinkPolicy::of(ctx.modes.linked)
}

/// Скорость для человека: `0.35x`.
fn speed_label(speed: Speed) -> String {
    format!("{}x", (speed.ratio().as_f64() * 100.0).round() / 100.0)
}

/// Дорожка низкая, поэтому шкала обнимает скорости клипа: у края стоит самая необычная из них,
/// но не ближе четырёхкратной. Обычное замедление вдвое не должно выглядеть обрывом.
fn top_level(curve: &SpeedCurve) -> f64 {
    const LEAST: f64 = 4.0;
    let (slowest, fastest) = curve.extremes();
    fastest.max(1.0 / slowest).max(LEAST).log10()
}

/// Один клип на экране: перевод моментов материала и скоростей в точки.
struct SpeedLineView<'a> {
    ctx: &'a ClipsContext<'a>,
    clip: &'a Clip,
    body: Rect,
    /// Какая скорость, в десятичных порядках, стоит у верхнего края линии.
    top_level: f64,
}

impl SpeedLineView<'_> {
    fn curve(&self) -> &SpeedCurve {
        self.clip.speed()
    }

    fn x(&self, source: Time) -> f32 {
        let at = self.clip.timeline_time_of(source);
        self.ctx.frame.screen_x(self.ctx.view, at)
    }

    /// Шкала логарифмическая, обычная скорость посередине: замедлению столько же места,
    /// сколько ускорению.
    fn y(&self, speed: f64) -> f32 {
        let level = (speed.log10() / self.top_level).clamp(-1.0, 1.0) as f32;
        let half = (self.body.height() / 2.0 - LEVEL_MARGIN).max(1.0);
        self.body.center().y - level * half
    }

    fn level(&self, section: usize) -> f32 {
        let speed = self.curve().section_speed(section).unwrap_or(Speed::NORMAL);
        self.y(speed.ratio().as_f64())
    }

    /// Место участка слева направо, без того, что занял переход.
    fn section_x(&self, section: usize) -> Rangef {
        let material = self.clip.source_range();
        let curve = self.curve();
        let start = section
            .checked_sub(1)
            .and_then(|point| curve.ramp_span(point))
            .map_or(material.start(), |(_, end)| end.max(material.start()));
        let end = curve
            .ramp_span(section)
            .map_or(material.end(), |(start, _)| start.min(material.end()));
        let (left, right) = (self.x(start), self.x(end));
        Rangef::new(left.min(right), left.max(right))
    }

    /// Виден ли у точки переход: между равными скоростями его нет.
    fn changes_at(&self, point: usize) -> bool {
        self.curve().section_speed(point) != self.curve().section_speed(point + 1)
    }

    /// Точка внутри клипа, а не за его обрезанным краем.
    fn holds_point(&self, point: usize) -> bool {
        let material = self.clip.source_range();
        let at = self.curve().points().get(point).map(|point| point.at);
        at.is_some_and(|at| material.start() < at && at < material.end())
    }

    /// Всё, за что можно взяться. Кто позже, тот лежит сверху.
    fn grips(&self) -> Vec<SpeedGrip> {
        let points = || (0..self.curve().points().len()).filter(|point| self.holds_point(*point));
        let mut grips: Vec<SpeedGrip> = (0..=self.curve().points().len())
            .map(SpeedGrip::Section)
            .collect();
        for point in points().filter(|point| self.changes_at(*point)) {
            grips.push(SpeedGrip::Ramp(point, RampSide::Before));
            grips.push(SpeedGrip::Ramp(point, RampSide::After));
        }
        grips.extend(points().map(SpeedGrip::Point));
        grips
    }

    fn center_of(&self, point: usize) -> Pos2 {
        let at = self.curve().points().get(point).map(|point| point.at);
        let at = at.unwrap_or(self.clip.source_start());
        let middle = (self.level(point) + self.level(point + 1)) / 2.0;
        Pos2::new(self.x(at), middle)
    }

    /// Ручка стоит на краю перехода, на высоте того участка, к которому он примыкает.
    fn ramp_grip_center(&self, point: usize, side: RampSide) -> Pos2 {
        let center = self.center_of(point).x;
        let (edge, section) = match (self.curve().ramp_span(point), side) {
            (Some((start, _)), RampSide::Before) => (self.x(start), point),
            (Some((_, end)), RampSide::After) => (self.x(end), point + 1),
            (None, _) => (center, point),
        };
        // На клипе, который идёт назад, «до точки» — справа от неё.
        let goes_left = (side == RampSide::Before) == self.runs_forward();
        let x = if goes_left {
            edge.min(center - RAMP_GRIP_DISTANCE)
        } else {
            edge.max(center + RAMP_GRIP_DISTANCE)
        };
        Pos2::new(x, self.level(section))
    }

    fn runs_forward(&self) -> bool {
        let material = self.clip.source_range();
        self.x(material.start()) <= self.x(material.end())
    }

    fn place_of(&self, grip: SpeedGrip) -> Rect {
        match grip {
            SpeedGrip::Section(section) => {
                let x = self.section_x(section);
                let level = self.level(section);
                // Края клипа остаются за обрезкой.
                let edge = edge_grab_width(self.body.width());
                let inside = self.body.x_range().shrink(edge);
                Rect::from_x_y_ranges(
                    x.min.max(inside.min)..=x.max.min(inside.max),
                    level - LINE_REACH..=level + LINE_REACH,
                )
            }
            SpeedGrip::Point(point) => Rect::from_center_size(self.center_of(point), GRIP_SIZE),
            SpeedGrip::Ramp(point, side) => {
                Rect::from_center_size(self.ramp_grip_center(point, side), GRIP_SIZE)
            }
        }
    }

    fn command(&self, document: &Project, curve: &SpeedCurve) -> Option<EditorCommand> {
        let clip = document.clip(self.clip.id())?;
        let gap = GapPolicy::of_magnet(self.ctx.modes.magnet);
        Some(set_speed(document, clip, curve, gap, links(self.ctx)))
    }

    /// Разовая правка: пункт меню, новая точка.
    fn apply(&self, curve: &SpeedCurve, actions: &mut Vec<TimelineAction>) {
        if curve != self.curve() {
            let command = self.command(self.ctx.document, curve);
            actions.extend(command.map(|command| EditorAction::Command(command).into()));
        }
    }

    /// Кадр протяжки. Считается от монтажа до неё, поэтому рука, вернувшаяся на место,
    /// возвращает всё как было.
    fn preview(&self, curve: &SpeedCurve, actions: &mut Vec<TimelineAction>) {
        if curve == self.curve() {
            return;
        }
        let before = self.ctx.before_drag;
        let unchanged = before
            .clip(self.clip.id())
            .is_some_and(|clip| clip.speed() == curve);
        let action = if unchanged {
            Some(EditorAction::PreviewNothing)
        } else {
            self.command(before, curve).map(EditorAction::Preview)
        };
        actions.extend(action.map(TimelineAction::from));
    }

    fn frame_length(&self) -> Time {
        self.ctx.document.settings().frame_rate().frame_duration()
    }

    fn serve(
        &self,
        ui: &Ui,
        state: &mut UiState,
        grip: SpeedGrip,
        response: &Response,
        actions: &mut Vec<TimelineAction>,
    ) {
        if response.clicked() || response.secondary_clicked() || response.drag_started() {
            let linked = self.ctx.modes.linked;
            hold_clip(state, self.ctx.document, self.clip.id(), linked);
        }
        self.follow_drag(ui, state, grip, response, actions);
        match grip {
            SpeedGrip::Section(section) => {
                if response.was_double_clicked()
                    && let Some(pointer) = response.interact_pointer_pos()
                {
                    self.add_point(pointer.x, actions);
                }
                menu::show_section(self, section, response, actions);
            }
            SpeedGrip::Point(point) => menu::show_point(self, point, response, actions),
            SpeedGrip::Ramp(..) => {}
        }
    }

    fn add_point(&self, x: f32, actions: &mut Vec<TimelineAction>) {
        let at = self.ctx.frame.time_at_screen_x(self.ctx.view, x);
        if let Some(curve) = with_point_shown_at(self.clip, at, self.frame_length()) {
            self.apply(&curve, actions);
        }
    }

    fn follow_drag(
        &self,
        ui: &Ui,
        state: &mut UiState,
        grip: SpeedGrip,
        response: &Response,
        actions: &mut Vec<TimelineAction>,
    ) {
        let (frame, view) = (self.ctx.frame, self.ctx.view);
        let speed_line = &mut state.timeline.speed_line;
        if response.drag_started()
            && let Some(pressed) = ui.input(|input| input.pointer.press_origin())
        {
            speed_line.hold(SpeedDrag {
                clip: self.clip.id(),
                grip,
                pressed_at: frame.time_at_screen_x(view, pressed.x),
                pressed_y: pressed.y,
                pixels_per_second: view.pixels_per_second(),
            });
            actions.push(EditorAction::BeginGesture.into());
        }
        let held = speed_line.drag();
        let Some(drag) = held.filter(|drag| drag.clip == self.clip.id() && drag.grip == grip)
        else {
            return;
        };
        if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
            && let Some(before) = self.ctx.before_drag.clip(self.clip.id())
        {
            let at = frame.time_at_screen_x(view, pointer.x);
            let raised = f64::from((drag.pressed_y - pointer.y) / TENFOLD_TRAVEL);
            let shift = GripShift {
                time: Time::from_ticks(at.ticks() - drag.pressed_at.ticks()),
                times: 10.0_f64.powf(raised),
            };
            let curve = dragged_curve(before, grip, shift, self.frame_length());
            self.preview(&curve, actions);
        }
        if response.drag_stopped() {
            speed_line.release();
            actions.push(EditorAction::CommitGesture.into());
        }
    }

    /// Курсор, подсказка и имя для программ чтения с экрана.
    fn explain(&self, grip: SpeedGrip, response: Response) {
        let (cursor, name, hint) = match grip {
            SpeedGrip::Section(section) => {
                let speed = self.curve().section_speed(section).unwrap_or(Speed::NORMAL);
                let name = format!("Speed {}", speed_label(speed));
                let hint = "Drag up or down. Double-click adds a speed point.".to_owned();
                (CursorIcon::ResizeVertical, name, hint)
            }
            SpeedGrip::Point(point) => (
                CursorIcon::ResizeHorizontal,
                format!("Speed point {}", point + 1),
                "Drag to move. Click to shape or delete.".to_owned(),
            ),
            SpeedGrip::Ramp(point, side) => {
                let name = match side {
                    RampSide::Before => format!("Ramp {} start", point + 1),
                    RampSide::After => format!("Ramp {} end", point + 1),
                };
                let hint = "Drag away for a smoother change, together for a jump.".to_owned();
                (CursorIcon::ResizeHorizontal, name, hint)
            }
        };
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
        let response = response.leads_to(&["clip.set_speeds"]);
        let response = response.on_hover_and_drag_cursor(cursor);
        if !response.ctx.input(|input| input.pointer.any_down()) {
            response.on_hover_text(format!("{name}\n{hint}"));
        }
    }
}
