//! Выделенный отрезок на таймлайне: полоса на линейке, подсветка дорожек и меню линейки.

use super::TimelineAction;
use super::clip_menu::editor_row;
use crate::config::AppConfig;
use crate::model::time::TimeRange;
use crate::timeline::layout::TimelineFrame;
use crate::timeline::view::TimelineView;
use crate::ui::editor_request::{EditorActionRequest as Do, RangeEdit};
use crate::widgets::menu::menu_frame;
use egui::{Rangef, Rect, Response, Stroke, Ui};

const TRACKS_ALPHA: f32 = 0.10;
const RULER_ALPHA: f32 = 0.35;
const EDGE_WIDTH: f32 = 2.0;

pub(super) fn paint(
    ui: &Ui,
    frame: TimelineFrame,
    view: TimelineView,
    range: TimeRange,
    config: &AppConfig,
) {
    let color = config.theme.accent_teal;
    let x = Rangef::new(
        frame.screen_x(view, range.start()),
        frame.screen_x(view, range.end()),
    );
    for (area, alpha) in [
        (frame.clips(), TRACKS_ALPHA),
        (frame.ruler_clips(), RULER_ALPHA),
    ] {
        let painter = ui.painter().with_clip_rect(area);
        painter.rect_filled(
            Rect::from_x_y_ranges(x, area.y_range()),
            0.0,
            color.gamma_multiply(alpha),
        );
        for edge in [x.min, x.max] {
            painter.vline(edge, area.y_range(), Stroke::new(EDGE_WIDTH, color));
        }
    }
}

pub(super) fn show_menu(
    response: &Response,
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    response.context_menu(|menu| {
        menu_frame(config).show(menu, |menu| {
            for (label, edit) in [
                ("Range start at playhead", RangeEdit::SetStart),
                ("Range end at playhead", RangeEdit::SetEnd),
                ("Range around clip", RangeEdit::AroundClip),
                ("Play range", RangeEdit::Play),
                ("Clear range", RangeEdit::Clear),
            ] {
                editor_row(menu, config, (label, Do::Range(edit)), actions);
            }
        });
    });
}
