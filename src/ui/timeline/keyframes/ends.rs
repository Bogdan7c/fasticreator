//! Защищённые края: штриховка там, где ключи держатся за край клипа, и отметки, которые тянут.
use super::{GRIP, LaneContext};
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        project::{Clip, ClipEnds, EndLengths, EndMarks},
        time::Time,
    },
    ui::timeline::TimelineAction,
    widgets::clip::paint_hatch,
};
use egui::{CursorIcon, Pos2, Rect, Sense, Stroke, Ui, Vec2};

/// Ушко отметки: за него её берут. Стоит у нижнего края: сверху его закрывали бы ромбы первого ряда.
const TAB: Vec2 = Vec2::new(12.0, 9.0);

/// Просили ли этот клип держать края.
pub(super) const fn is_asked(clip: &Clip) -> bool {
    matches!(clip.ends(), ClipEnds::Kept(_))
}

/// Другое положение переключателя.
pub(super) fn switched(clip: &Clip, is_on: bool) -> ClipEnds {
    if is_on {
        return ClipEnds::Loose;
    }
    if clip.ends_by_keys().is_some() {
        return ClipEnds::Kept(EndMarks::Auto);
    }
    // Спокойной середины у ключей нет: отметки встают по четвертям, дальше их ведёт рука.
    let quarter = Time::from_ticks(clip.duration().ticks() / 4);
    ClipEnds::Kept(EndMarks::Placed(EndLengths {
        entrance: quarter,
        exit: quarter,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    Entrance,
    Exit,
}

/// Штриховка краёв. Рисуется под кривыми и ключами. `area` — место ключей без столбца названий.
pub(super) fn shade(ui: &Ui, area: Rect, context: &LaneContext<'_>) {
    let Some(ends) = context.ends else {
        return;
    };
    let length = context.clip.duration();
    let exit_at = Time::from_ticks(length.ticks() - ends.exit.ticks());
    for (from, to) in [(Time::ZERO, ends.entrance), (exit_at, length)] {
        let zone = Rect::from_x_y_ranges(context.x_of(from)..=context.x_of(to), area.y_range());
        paint_hatch(&ui.painter_at(area), zone, &context.config.theme);
    }
}

/// Отметки, которые тянут.
pub(super) fn show(
    ui: &Ui,
    area: Rect,
    actions: &mut Vec<TimelineAction>,
    context: &LaneContext<'_>,
) {
    let Some(ends) = context.ends else {
        return;
    };
    let clip = context.clip;
    let length = clip.duration();
    let theme = &context.config.theme;
    let painter = ui.painter_at(area);
    let exit_at = Time::from_ticks(length.ticks() - ends.exit.ticks());
    for (side, mark) in [(Side::Entrance, ends.entrance), (Side::Exit, exit_at)] {
        let x = context.x_of(mark);
        let tab = Rect::from_center_size(Pos2::new(x, area.bottom() - GRIP - TAB.y / 2.0), TAB);
        let id = ui.make_persistent_id(("clip-end-mark", clip.id().value(), side));
        let sense = if context.locked {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let response = ui.interact(tab.intersect(area), id, sense);
        let is_held = response.hovered() || response.dragged();
        let color = if is_held {
            theme.accent
        } else {
            theme.fade_line
        };
        painter.vline(x, area.y_range(), Stroke::new(1.0, color));
        painter.rect_filled(tab.shrink2(Vec2::new(3.0, 1.0)), 2.0, color);
        let command = |ends| EditorCommand::SetClipEnds {
            clip: clip.id(),
            ends,
        };
        if response.drag_started() {
            actions.push(EditorAction::BeginGesture.into());
        }
        if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let at = context.frame.time_at_screen_x(context.view, pointer.x);
            let whole = context.rate.nearest_frame_start(at.max(Time::ZERO));
            let local = Time::from_ticks(whole.ticks() - clip.start().ticks());
            let lengths = moved(ends, side, local, length);
            let placed = ClipEnds::Kept(EndMarks::Placed(lengths));
            actions.push(EditorAction::Preview(command(placed)).into());
        }
        if response.drag_stopped() {
            actions.push(EditorAction::CommitGesture.into());
        }
        if response.double_clicked() {
            let auto = command(ClipEnds::Kept(EndMarks::Auto));
            actions.push(EditorAction::Command(auto).into());
        }
        response
            .on_hover_cursor(CursorIcon::ResizeHorizontal)
            .on_hover_text(
                "Keyframes in the hatched part keep their speed when the clip changes its length. \
                 Double-click: find it by the keyframes.",
            );
    }
}

/// Отметка под рукой упирается в край клипа и в другую отметку.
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
