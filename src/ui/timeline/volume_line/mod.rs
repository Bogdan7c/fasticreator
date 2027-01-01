//! Линия громкости на звуковом клипе: чем выше, тем громче.
//!
//! Участок тянут вверх и вниз, двойной щелчок ставит точку, точку тянут куда угодно.
//! Модуль рисует и принимает мышь; что получится от протяжки, считает `editor::volume_edit`.

mod paint;

use super::TimelineAction;
use super::clips::ClipsContext;
use super::gesture::hold_clip;
use super::grab::edge_grab_width;
use crate::editor::volume_edit::{
    VolumeGrip, VolumeShift, commands_for_line, dragged_line, with_point_at, without_point,
};
use crate::editor::{EditorAction, EditorCommand};
use crate::model::{
    keyframe::Keyframe,
    media::MediaKind,
    project::{Clip, VolumeLine},
    sound_mix::Volume,
    time::Time,
    volume_scale::{share_of, volume_text},
};
use crate::state::{
    UiState,
    sound_drag::{SoundDrag, UndecidedGrip, VolumeLineDrag},
};
use crate::widgets::clicks::Clicks as _;
use crate::widgets::clip::clip_body;
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::menu::{MENU_WIDTH, menu_header, menu_row};
use egui::{CursorIcon, Id, Pos2, Rect, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType};

/// Линия не прижимается к самому краю клипа.
const LEVEL_MARGIN: f32 = 3.0;
/// Столько точек экрана рука проходит на всю шкалу. Сама линия ниже: на высоте дорожки одна
/// точка меняла бы громкость сразу на два децибела.
const FULL_TRAVEL: f32 = 180.0;
/// Насколько мимо линии можно попасть. Больше нельзя: за остальное место двигают клип.
const LINE_REACH: f32 = 4.0;
const POINT_SIZE: Vec2 = Vec2::new(12.0, 12.0);
/// Пока рука ушла вбок не дальше этого, точка меняет только громкость.
const SIDEWAYS_SLACK: f32 = 4.0;
/// С такого сдвига видно, куда тянет рука.
const DECISIVE_MOVE: f32 = 3.0;
/// На более узком клипе линию только видно.
const MIN_CLIP_WIDTH: f32 = 28.0;

/// Можно ли взяться за линию: дорожка не заперта, и в руке обычная стрелка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LineAccess {
    Editable,
    ViewOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragDirection {
    UpOrDown,
    Sideways,
}

/// Куда рука тянет от места нажатия. Пока она почти не сдвинулась, не известно.
fn drag_direction(ui: &Ui) -> Option<DragDirection> {
    let (pressed, now) =
        ui.input(|input| input.pointer.press_origin().zip(input.pointer.latest_pos()))?;
    let moved = now - pressed;
    if moved.length() < DECISIVE_MOVE {
        return None;
    }
    Some(if moved.x.abs() > moved.y.abs() {
        DragDirection::Sideways
    } else {
        DragDirection::UpOrDown
    })
}

/// Линия идёт через середину клипа, а за середину его и двигают. Поэтому протяжка вбок
/// достаётся самому клипу `widget`. Зовут до того, как клип прочёл свой ввод.
pub(super) fn pass_sideways_drag(ui: &Ui, state: &mut UiState, clip: &Clip, widget: Id) {
    let hand = &mut state.timeline.sound_hand;
    let touched = hand
        .undecided()
        .is_some_and(|touched| touched.clip == clip.id());
    if touched && drag_direction(ui) == Some(DragDirection::Sideways) {
        hand.release();
        ui.ctx().set_dragged_id(widget);
    }
}

pub(super) fn has_line(clip: &Clip) -> bool {
    clip.stream() == MediaKind::Audio && !clip.is_adjustment()
}

/// Один клип на экране: перевод времени и громкости в точки.
pub(super) struct VolumeLineView<'a> {
    ctx: &'a ClipsContext<'a>,
    clip: &'a Clip,
    chip: Rect,
    access: LineAccess,
    body: Rect,
    line: VolumeLine,
}

impl<'a> VolumeLineView<'a> {
    pub(super) fn new(
        ctx: &'a ClipsContext<'a>,
        clip: &'a Clip,
        (chip, access): (Rect, LineAccess),
    ) -> Self {
        Self {
            ctx,
            clip,
            chip,
            access,
            body: clip_body(chip),
            line: clip.volume_line(),
        }
    }
}

impl VolumeLineView<'_> {
    /// Показывает саму линию и отдаёт правки, которые сделала рука. Щелчки по ней — это щелчки
    /// по клипу: их получает `on_line`.
    pub(super) fn show_line(
        &self,
        ui: &Ui,
        state: &mut UiState,
        actions: &mut Vec<TimelineAction>,
        mut on_line: impl FnMut(&Response, &mut UiState, &mut Vec<TimelineAction>),
    ) {
        if !has_line(self.clip) {
            return;
        }
        let sections = (0..=self.line.keys().len()).map(VolumeGrip::Section);
        let active = self.serve_all(ui, state, sections, actions, |response, state, actions| {
            on_line(response, state, actions);
        });
        paint::paint_line(&self.painter(ui), self, active);
    }

    /// Показывает точки и число у руки. Зовут последним: точки лежат поверх всего на клипе.
    pub(super) fn show_points(
        &self,
        ui: &Ui,
        state: &mut UiState,
        actions: &mut Vec<TimelineAction>,
    ) {
        if !has_line(self.clip) {
            return;
        }
        let points = (0..self.line.keys().len()).map(VolumeGrip::Point);
        // У точки своё меню, клипу её щелчки не достаются.
        let active = self.serve_all(ui, state, points, actions, |_, _, _| {});
        let in_hand = self.held(state).map(|drag| drag.grip);
        paint::paint_points(&self.painter(ui), self, active, in_hand);
    }

    /// Обслуживает мышь на ручках `grips`. Отвечает, какую из них подсветить.
    fn serve_all(
        &self,
        ui: &Ui,
        state: &mut UiState,
        grips: impl Iterator<Item = VolumeGrip>,
        actions: &mut Vec<TimelineAction>,
        mut served: impl FnMut(&Response, &mut UiState, &mut Vec<TimelineAction>),
    ) -> Option<VolumeGrip> {
        let mut active = self.held(state).map(|drag| drag.grip);
        let reachable = self.chip.width() >= MIN_CLIP_WIDTH || active.is_some();
        if self.access == LineAccess::ViewOnly || !reachable {
            return active;
        }
        // Клавиатуре на линии делать нечего, а кусочков у неё много: Tab их пропускает.
        let sense = Sense::click_and_drag() - Sense::FOCUSABLE;
        for grip in grips {
            for (id, place) in self.handles(grip, self.held(state)) {
                let response = ui.interact(place, id, sense);
                self.serve(ui, state, grip, &response, actions);
                served(&response, state, actions);
                if active.is_none() && response.hovered() {
                    active = Some(grip);
                }
                self.explain(grip, response);
            }
        }
        active
    }

    fn held(&self, state: &UiState) -> Option<VolumeLineDrag> {
        let drag = state.timeline.sound_hand.line();
        drag.filter(|drag| drag.clip == self.clip.id())
    }

    fn painter(&self, ui: &Ui) -> egui::Painter {
        let shown = self.chip.intersect(self.ctx.frame.clips());
        ui.painter().with_clip_rect(shown)
    }

    fn x(&self, local: Time) -> f32 {
        let at = self.clip.key_on_timeline(local);
        self.ctx.frame.screen_x(self.ctx.view, at)
    }

    fn y(&self, volume: Volume) -> f32 {
        let room = (self.body.height() - 2.0 * LEVEL_MARGIN).max(1.0);
        self.body.bottom() - LEVEL_MARGIN - share_of(volume) * room
    }

    fn local_at(&self, x: f32) -> Time {
        let at = self.ctx.frame.time_at_screen_x(self.ctx.view, x);
        self.clip
            .local_time(at)
            .clamp(Time::ZERO, self.clip.duration())
    }

    fn center_of(&self, key: &Keyframe) -> Pos2 {
        Pos2::new(self.x(key.at), self.y(Volume::from_percent(key.value)))
    }

    /// От какого до какого момента тянется участок.
    fn section_span(&self, section: usize) -> (Time, Time) {
        let keys = self.line.keys();
        let start = section.checked_sub(1).and_then(|index| keys.get(index));
        (
            start.map_or(Time::ZERO, |key| key.at),
            keys.get(section).map_or(self.clip.duration(), |key| key.at),
        )
    }

    /// Где линия ловит указатель. Наклонный участок — это несколько ступенек: одна общая
    /// рамка закрыла бы собой половину клипа, и его было бы не сдвинуть.
    fn places_of(&self, grip: VolumeGrip) -> Vec<Rect> {
        match grip {
            VolumeGrip::Point(point) => self
                .line
                .keys()
                .get(point)
                .map(|key| Rect::from_center_size(self.center_of(key), POINT_SIZE))
                .into_iter()
                .collect(),
            VolumeGrip::Section(section) => {
                let (start, end) = self.section_span(section);
                // Края клипа остаются за обрезкой.
                let edge = edge_grab_width(self.body.width());
                let inside = self.body.x_range().shrink(edge);
                let shown = self.ctx.frame.clips_x();
                let left = self.x(start).max(inside.min).max(shown.min);
                let right = self.x(end).min(inside.max).min(shown.max);
                if right <= left {
                    return Vec::new();
                }
                paint::steps(self, left, right)
                    .into_iter()
                    .map(|(x, y)| Rect::from_x_y_ranges(x, y.expand(LINE_REACH)))
                    .collect()
            }
        }
    }

    /// Места, где эту ручку ловит мышь. Та, что уже в руке, живёт и за краем вида: иначе
    /// протяжка замерла бы на полпути.
    fn handles(&self, grip: VolumeGrip, held: Option<VolumeLineDrag>) -> Vec<(Id, Rect)> {
        if let Some(drag) = held.filter(|drag| drag.grip == grip) {
            let place = Rect::from_center_size(drag.pressed, POINT_SIZE);
            return vec![(drag.handle, place)];
        }
        let places = self.places_of(grip).into_iter().enumerate();
        places
            .map(|(piece, place)| {
                let id = Id::new(("timeline_volume", self.clip.id(), grip, piece));
                (id, place.intersect(self.ctx.frame.clips()))
            })
            .filter(|(_, place)| place.is_positive())
            .collect()
    }

    fn command(&self, before: &VolumeLine, line: &VolumeLine) -> EditorCommand {
        EditorCommand::Group(commands_for_line(self.clip.id(), before, line))
    }

    /// Разовая правка: новая точка, пункт меню.
    fn apply(&self, line: VolumeLine, actions: &mut Vec<TimelineAction>) {
        if line != self.line {
            actions.push(EditorAction::Command(self.command(&self.line, &line)).into());
        }
    }

    fn frame_length(&self) -> Time {
        self.ctx.document.settings().frame_rate().frame_duration()
    }

    fn serve(
        &self,
        ui: &Ui,
        state: &mut UiState,
        grip: VolumeGrip,
        response: &Response,
        actions: &mut Vec<TimelineAction>,
    ) {
        self.follow_drag(ui, state, grip, response, actions);
        match grip {
            VolumeGrip::Point(point) => self.show_point_menu(point, response, actions),
            VolumeGrip::Section(_) => {
                if response.was_double_clicked()
                    && let Some(pointer) = response.interact_pointer_pos()
                {
                    self.add_point(pointer.x, actions);
                }
            }
        }
    }

    /// Точка встаёт на сетку кадров монтажа, как и ключи, поставленные под курсором.
    fn add_point(&self, x: f32, actions: &mut Vec<TimelineAction>) {
        let frame = self.frame_length().ticks();
        let on_timeline = self.clip.key_on_timeline(self.local_at(x)).ticks();
        let frames = (on_timeline as f64 / frame as f64).round() as i64;
        let at = self
            .clip
            .local_time(Time::from_ticks(frames * frame))
            .clamp(Time::ZERO, self.clip.duration());
        if let Some(line) = with_point_at(&self.line, at) {
            self.apply(line, actions);
        }
    }

    fn follow_drag(
        &self,
        ui: &Ui,
        state: &mut UiState,
        grip: VolumeGrip,
        response: &Response,
        actions: &mut Vec<TimelineAction>,
    ) {
        let hand = &mut state.timeline.sound_hand;
        let touched = UndecidedGrip {
            clip: self.clip.id(),
            handle: response.id,
        };
        // Точку тянут куда угодно, а участок — только вверх и вниз: вбок уезжает сам клип.
        let taken = match grip {
            VolumeGrip::Point(_) => response.drag_started(),
            VolumeGrip::Section(_) => {
                if response.drag_started() {
                    hand.touch(touched);
                }
                hand.undecided() == Some(touched)
                    && drag_direction(ui) == Some(DragDirection::UpOrDown)
            }
        };
        if taken && let Some(pressed) = ui.input(|input| input.pointer.press_origin()) {
            hand.hold(SoundDrag::Line(VolumeLineDrag {
                clip: self.clip.id(),
                grip,
                handle: response.id,
                pressed_at: self.ctx.frame.time_at_screen_x(self.ctx.view, pressed.x),
                pressed,
            }));
            actions.push(EditorAction::BeginGesture.into());
            // Как и при переносе: что в руке, то и выделено, и его громкость видна в инспекторе.
            let linked = self.ctx.modes.linked;
            hold_clip(state, self.ctx.document, self.clip.id(), linked);
        }
        let hand = &mut state.timeline.sound_hand;
        if response.drag_stopped() && hand.undecided() == Some(touched) {
            hand.release();
        }
        let Some(drag) = hand
            .line()
            .filter(|drag| drag.clip == self.clip.id() && drag.grip == grip)
        else {
            return;
        };
        if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
            && let Some(before) = self.ctx.before_drag.clip(self.clip.id())
        {
            let shift = self.shift_of(&drag, pointer);
            let limits = (before.duration(), self.frame_length());
            let before = before.volume_line();
            let line = dragged_line(&before, grip, shift, limits);
            if line != self.line {
                // Рука вернулась на место — монтаж снова точно такой, каким был.
                let action = if line == before {
                    EditorAction::PreviewNothing
                } else {
                    EditorAction::Preview(self.command(&before, &line))
                };
                actions.push(action.into());
            }
        }
        if response.drag_stopped() {
            hand.release();
            actions.push(EditorAction::CommitGesture.into());
        }
    }

    fn shift_of(&self, drag: &VolumeLineDrag, pointer: Pos2) -> VolumeShift {
        let at = self.ctx.frame.time_at_screen_x(self.ctx.view, pointer.x);
        let frame = self.frame_length().ticks();
        let time = if (pointer.x - drag.pressed.x).abs() < SIDEWAYS_SLACK {
            Time::ZERO
        } else {
            let passed = at.ticks() - drag.pressed_at.ticks();
            let frames = (passed as f64 / frame as f64).round() as i64;
            Time::from_ticks(frames * frame)
        };
        VolumeShift {
            time,
            travel: (drag.pressed.y - pointer.y) / FULL_TRAVEL,
        }
    }

    /// Меню есть только у точки: на линии открывается обычное меню клипа.
    fn show_point_menu(
        &self,
        point: usize,
        response: &Response,
        actions: &mut Vec<TimelineAction>,
    ) {
        let config = self.ctx.config;
        response.context_menu(|menu| {
            menu.set_min_width(MENU_WIDTH);
            menu_header(menu, "Volume", config);
            if menu_row(menu, "Delete volume point", config)
                .leads_to(&["key.delete", "knob.stop", "clip.set_look"])
                .clicked()
            {
                self.apply(without_point(&self.line, point), actions);
                menu.close();
            }
            if menu_row(menu, "Reset volume", config)
                .leads_to(&["clip.set_look", "knob.stop"])
                .clicked()
            {
                self.apply(VolumeLine::Level(Volume::UNITY), actions);
                menu.close();
            }
        });
    }

    /// Громкость, которую показывает подпись этой ручки. У наклонного участка она под указателем.
    fn volume_of(&self, grip: VolumeGrip, pointer: Option<Pos2>) -> Volume {
        match grip {
            VolumeGrip::Point(point) => self
                .line
                .keys()
                .get(point)
                .map_or(Volume::UNITY, |key| Volume::from_percent(key.value)),
            VolumeGrip::Section(section) => {
                let (start, end) = self.section_span(section);
                let at = pointer.map_or(start, |pointer| self.local_at(pointer.x));
                self.line.at(at.clamp(start, end))
            }
        }
    }

    /// Курсор, подсказка и имя для программ чтения с экрана.
    fn explain(&self, grip: VolumeGrip, response: Response) {
        let (cursor, name, hint) = match grip {
            VolumeGrip::Section(_) => (
                CursorIcon::ResizeVertical,
                "Clip volume line".to_owned(),
                "Drag up or down. Double-click adds a point.",
            ),
            VolumeGrip::Point(point) => (
                CursorIcon::Move,
                format!("Volume point {}", point + 1),
                "Drag to move. Right-click to delete.",
            ),
        };
        let volume = volume_text(self.volume_of(grip, response.hover_pos()));
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
        let response = response.leads_to(&["clip.set_look", "key.set", "key.delete", "knob.stop"]);
        let response = response.on_hover_and_drag_cursor(cursor);
        if !response.ctx.input(|input| input.pointer.any_down()) {
            response.on_hover_text(format!("{volume} dB\n{hint}"));
        }
    }
}
