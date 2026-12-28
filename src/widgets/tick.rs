//! Галочка в трёх положениях: взято, не взято, взято частью.
use crate::{
    config::AppConfig,
    state::variants::Tick,
    theme::shape::SMALL_RADIUS,
    widgets::{
        chrome::draw_focus_ring,
        control::{Availability, ControlState, Selection, allocate_control},
    },
};
use egui::{Pos2, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};

const LINE: f32 = 1.6;

/// Рисует галочку со стороной `side`. Нажимают её мышью, а с фокусом — пробелом.
pub fn tick(ui: &mut Ui, side: f32, tick: Tick, label: &str, config: &AppConfig) -> Response {
    let theme = &config.theme;
    let ready = Availability::enabled();
    let response = allocate_control(ui, Vec2::splat(side), Sense::click(), ready);
    let square = response.rect;
    let state = ControlState::of(&response, Selection::of(tick != Tick::Off), ready);
    let painter = ui.painter_at(square);
    let ink = Stroke::new(LINE, theme.on_contrast);
    let at = |x: f32, y: f32| square.min + square.size() * Vec2::new(x, y);
    match tick {
        Tick::Off => {
            let edge = Stroke::new(1.0, theme.text_secondary);
            painter.rect_stroke(square, SMALL_RADIUS, edge, StrokeKind::Inside);
        }
        Tick::On | Tick::Partly => {
            let fill = if response.hovered() {
                theme.contrast_hover
            } else {
                theme.contrast
            };
            painter.rect_filled(square, SMALL_RADIUS, fill);
        }
    }
    let line = |from: Pos2, to: Pos2| painter.line_segment([from, to], ink);
    match tick {
        Tick::Off => {}
        Tick::On => {
            line(at(0.26, 0.52), at(0.44, 0.70));
            line(at(0.44, 0.70), at(0.75, 0.32));
        }
        Tick::Partly => {
            line(at(0.27, 0.5), at(0.73, 0.5));
        }
    }
    draw_focus_ring(ui, square, SMALL_RADIUS, state, config);
    response.widget_info(|| {
        // Третье положение словом не назвать «включено» или «выключено»: программа чтения услышит одно имя.
        if tick == Tick::Partly {
            WidgetInfo::labeled(WidgetType::Checkbox, true, format!("{label}, partly"))
        } else {
            WidgetInfo::selected(WidgetType::Checkbox, true, tick == Tick::On, label)
        }
    });
    response
}
