//! Редакторы кривой, градиента, сетки и круга цвета: точки, которые тянут мышью.
//!
//! Правила у всех одни: щелчок по пустому месту добавляет точку, правая кнопка на точке убирает её.
//! Виджет отдаёт новое значение целиком, а хранит его документ.
mod backdrop;
mod curve;
mod gradient;
mod grid;
mod warper;

pub use backdrop::{hue_color, paint_scope_hues};
pub use curve::{CurveView, curve_points};
pub use gradient::{gradient_stops, selected_stop};
pub use grid::grid_nodes;
pub use warper::color_warper;

use crate::{theme::AppTheme, widgets::control::Availability};
use egui::{Id, Painter, Pos2, Response, Sense, Stroke, Ui};

const HANDLE_RADIUS: f32 = 4.5;
/// С такого расстояния точка считается взятой.
const HANDLE_REACH: f32 = 10.0;

/// Что произошло с редактором за кадр.
pub struct ShapeEdit<T> {
    pub changed: Option<T>,
    pub response: Response,
}

/// Что мышь делает с точками.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Gesture {
    /// Точку взяли или на неё нажали.
    Take(usize),
    /// Точку номер `index` ведут за мышью.
    Move {
        index: usize,
        to: Pos2,
    },
    /// Нажали на пустое место.
    Add(Pos2),
    Remove(usize),
}

/// Как пользоваться редактором. Кто уже что-то сдвинул, тот знает, а подсказка закрывала бы
/// соседний график.
fn hint(response: Response, is_untouched: bool, text: &str) -> Response {
    if is_untouched {
        response.on_hover_text(text)
    } else {
        response
    }
}

fn sense(availability: Availability) -> Sense {
    if availability.is_enabled() {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    }
}

/// Читает жест. `points` — где точки сейчас нарисованы.
fn gesture(ui: &Ui, response: &Response, points: &[Pos2]) -> Option<Gesture> {
    let held = held_id(response);
    let pointer = response.interact_pointer_pos();
    if response.drag_started() {
        // Движение начинается чуть позже нажатия: берём то, на что нажали.
        let origin = ui.input(|input| input.pointer.press_origin()).or(pointer)?;
        let Some(index) = nearest(points, origin) else {
            return Some(Gesture::Add(origin));
        };
        hold(ui, response, index);
        return Some(Gesture::Take(index));
    }
    if response.dragged() {
        let index = ui.data(|kept| kept.get_temp::<usize>(held))?;
        let to = pointer?;
        return Some(Gesture::Move { index, to });
    }
    if response.drag_stopped() {
        ui.data_mut(|kept| kept.remove_temp::<usize>(held));
    }
    if response.secondary_clicked() {
        return nearest(points, pointer?).map(Gesture::Remove);
    }
    if response.clicked() {
        let at = pointer?;
        return Some(nearest(points, at).map_or(Gesture::Add(at), Gesture::Take));
    }
    None
}

fn held_id(response: &Response) -> Id {
    response.id.with("held")
}

/// Запоминает точку, которую ведёт мышь: новую точку можно тянуть сразу.
fn hold(ui: &Ui, response: &Response, index: usize) {
    if response.dragged() {
        ui.data_mut(|kept| kept.insert_temp(held_id(response), index));
    }
}

/// Ближайшая точка, до которой мышь дотягивается.
fn nearest(points: &[Pos2], to: Pos2) -> Option<usize> {
    let distances = points.iter().map(|point| point.distance(to)).enumerate();
    distances
        .filter(|(_, distance)| *distance <= HANDLE_REACH)
        .min_by(|(_, left), (_, right)| left.total_cmp(right))
        .map(|(index, _)| index)
}

/// Кружок точки: под мышью он цвета акцента.
fn paint_handle(painter: &Painter, center: Pos2, pointer: Option<Pos2>, theme: &AppTheme) {
    let is_near = pointer.is_some_and(|pointer| pointer.distance(center) <= HANDLE_REACH);
    let color = if is_near {
        theme.accent
    } else {
        theme.text_primary
    };
    let edge = Stroke::new(1.0, theme.panel_bg);
    painter.circle(center, HANDLE_RADIUS, color, edge);
}
