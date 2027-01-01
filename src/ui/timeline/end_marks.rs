//! Две отметки: где кончается появление и где начинается уход. Их тянут у ключей клипа и у открытой
//! графики.
use super::TimelineAction;
use crate::widgets::clicks::Clicks as _;
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::{project::EndLengths, settings::FrameRate, time::Time},
    timeline::{layout::TimelineFrame, view::TimelineView},
    widgets::{chrome::report_button_accessibility, clip::paint_hatch, control::Availability},
};
use egui::{CursorIcon, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};

/// Ушко отметки: за него её берут.
pub(super) const TAB: Vec2 = Vec2::new(12.0, 9.0);

/// Отрезок монтажа, у которого есть появление и уход.
pub(super) struct EndMarks<'a> {
    pub(super) id: Id,
    pub(super) frame: TimelineFrame,
    pub(super) view: TimelineView,
    pub(super) start: Time,
    pub(super) length: Time,
    pub(super) ends: EndLengths,
    pub(super) rate: FrameRate,
    pub(super) availability: Availability,
    pub(super) hint: &'static str,
    /// Имя языка, которым границы кладут в проект.
    pub(super) leads_to: &'static str,
    pub(super) config: &'a AppConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    Entrance,
    Exit,
}

impl Side {
    const fn name(self) -> &'static str {
        match self {
            Self::Entrance => "End of the entrance",
            Self::Exit => "Start of the exit",
        }
    }
}

impl EndMarks<'_> {
    /// Где на экране момент `local` от начала отрезка.
    pub(super) fn x_of(&self, local: Time) -> f32 {
        let at = self.start.ticks().saturating_add(local.ticks());
        self.frame.screen_x(self.view, Time::from_ticks(at))
    }

    pub(super) fn exit_at(&self) -> Time {
        Time::from_ticks(self.length.ticks() - self.ends.exit.ticks())
    }

    /// Штриховка появления и ухода.
    pub(super) fn shade(&self, ui: &Ui, area: Rect) {
        for (from, to) in [
            (Time::ZERO, self.ends.entrance),
            (self.exit_at(), self.length),
        ] {
            let zone = Rect::from_x_y_ranges(self.x_of(from)..=self.x_of(to), area.y_range());
            paint_hatch(&ui.painter_at(area), zone, &self.config.theme);
        }
    }

    /// Сами отметки. `tab_y` — середина ушка по высоте; `command` делает правку из новых длин, а из `None` —
    /// возврат к тому, что подсказывает содержимое.
    pub(super) fn show(
        &self,
        ui: &Ui,
        area: Rect,
        tab_y: f32,
        command: impl Fn(Option<EndLengths>) -> EditorCommand,
        actions: &mut Vec<TimelineAction>,
    ) {
        let theme = &self.config.theme;
        let painter = ui.painter_at(area);
        for (side, mark) in [
            (Side::Entrance, self.ends.entrance),
            (Side::Exit, self.exit_at()),
        ] {
            let x = self.x_of(mark);
            let tab = Rect::from_center_size(Pos2::new(x, tab_y), TAB);
            let sense = if self.availability.is_enabled() {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            };
            let response = ui.interact(tab.intersect(area), self.id.with(side), sense);
            report_button_accessibility(&response, self.availability, side.name());
            let response = response.leads_to(&[self.leads_to]);
            let is_held = response.hovered() || response.dragged();
            let color = if is_held {
                theme.accent
            } else {
                theme.fade_line
            };
            painter.vline(x, area.y_range(), Stroke::new(1.0, color));
            painter.rect_filled(tab.shrink2(Vec2::new(3.0, 1.0)), 2.0, color);
            if response.drag_started() {
                actions.push(EditorAction::BeginGesture.into());
            }
            if response.dragged()
                && let Some(pointer) = response.interact_pointer_pos()
            {
                let at = self.frame.time_at_screen_x(self.view, pointer.x);
                let whole = self.rate.nearest_frame_start(at.max(Time::ZERO));
                let local = Time::from_ticks(whole.ticks() - self.start.ticks());
                let placed = moved(self.ends, side, local, self.length);
                actions.push(EditorAction::Preview(command(Some(placed))).into());
            }
            if response.drag_stopped() {
                actions.push(EditorAction::CommitGesture.into());
            }
            if response.was_double_clicked() {
                actions.push(EditorAction::Command(command(None)).into());
            }
            response
                .on_hover_cursor(CursorIcon::ResizeHorizontal)
                .on_hover_text(self.hint);
        }
    }
}

/// Отметка под рукой упирается в край отрезка и в другую отметку.
fn moved(ends: EndLengths, side: Side, local: Time, length: Time) -> EndLengths {
    let inside =
        |time: i64, other: Time| Time::from_ticks(time.clamp(0, length.ticks() - other.ticks()));
    match side {
        Side::Entrance => EndLengths {
            entrance: inside(local.ticks(), ends.exit),
            ..ends
        },
        Side::Exit => EndLengths {
            exit: inside(length.ticks() - local.ticks(), ends.entrance),
            ..ends
        },
    }
}
