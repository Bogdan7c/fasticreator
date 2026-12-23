//! Сетка поверх поля с соотношением сторон кадра: узлы тянут, картинка идёт за ними.
use super::{Gesture, ShapeEdit, gesture, paint_handle, sense};
use crate::{
    config::AppConfig,
    theme::shape::SMALL_RADIUS,
    widgets::{chrome::report_button_accessibility, control::Availability},
};
use effect_catalog::{Grid, Span};
use egui::{Pos2, Rect, Stroke, Ui, Vec2};

/// Поле вокруг сетки: узел можно вывести за край.
const MARGIN: f32 = 18.0;
const TALLEST: f32 = 200.0;
const HINT: &str = "Drag a point, right-click to put it back";

/// `aspect` — ширина кадра к высоте.
pub fn grid_nodes(
    ui: &mut Ui,
    label: &str,
    grid: &Grid,
    limits: Span,
    aspect: f32,
    availability: Availability,
    config: &AppConfig,
) -> ShapeEdit<Grid> {
    let theme = &config.theme;
    let width = ui.available_width();
    let height = ((width - 2.0 * MARGIN) / aspect + 2.0 * MARGIN).min(TALLEST);
    let (place, response) = ui.allocate_exact_size(Vec2::new(width, height), sense(availability));
    report_button_accessibility(&response, availability, label);
    let room = place.shrink(MARGIN);
    let fitting = Vec2::new(room.width().min(room.height() * aspect), room.height());
    let field = Field {
        area: Rect::from_center_size(room.center(), fitting),
        size: grid.size(),
    };
    let nodes: Vec<Pos2> = grid
        .shifts()
        .iter()
        .enumerate()
        .map(|(index, shift)| field.shown(index, *shift))
        .collect();
    let changed = match gesture(ui, &response, &nodes) {
        Some(Gesture::Move { index, to }) => {
            let shift = field.shift(index, to).map(|part| limits.clamp(part));
            grid.with_shift(index, shift)
        }
        Some(Gesture::Remove(index)) => grid.with_shift(index, [0.0; 2]),
        // Число узлов задаёт эффект.
        Some(Gesture::Add(_) | Gesture::Take(_)) | None => None,
    };
    let changed = changed.filter(|next| next != grid);

    let painter = ui.painter_at(place);
    painter.rect_filled(place, SMALL_RADIUS, theme.lane_bg);
    painter.rect_filled(field.area, 0.0, theme.surface_hover);
    let line = Stroke::new(1.0, theme.text_secondary);
    let [columns, _] = grid.size();
    for (index, node) in nodes.iter().enumerate() {
        let right = (index + 1) % columns != 0;
        let neighbours = [right.then_some(index + 1), Some(index + columns)];
        for next in neighbours.into_iter().flatten() {
            if let Some(next) = nodes.get(next) {
                painter.line_segment([*node, *next], line);
            }
        }
    }
    for node in nodes {
        paint_handle(&painter, node, response.hover_pos(), theme);
    }
    ShapeEdit {
        changed,
        response: response.on_hover_text(HINT),
    }
}

/// Где узлы стоят, пока их не сдвинули.
struct Field {
    area: Rect,
    size: [usize; 2],
}

impl Field {
    fn rest(&self, index: usize) -> Pos2 {
        let [columns, rows] = self.size;
        let share = Vec2::new(
            (index % columns) as f32 / (columns - 1) as f32,
            (index / columns) as f32 / (rows - 1) as f32,
        );
        self.area.min + share * self.area.size()
    }

    fn shown(&self, index: usize, [x, y]: [f32; 2]) -> Pos2 {
        self.rest(index) + Vec2::new(x, y) * self.area.size()
    }

    fn shift(&self, index: usize, to: Pos2) -> [f32; 2] {
        let shift = (to - self.rest(index)) / self.area.size();
        [shift.x, shift.y]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_stays_under_the_mouse() {
        let field = Field {
            area: Rect::from_min_size(Pos2::new(5.0, 7.0), Vec2::new(160.0, 90.0)),
            size: [5, 3],
        };
        assert_eq!(field.rest(0), field.area.min);
        assert_eq!(field.rest(14), field.area.max);
        let [x, y] = field.shift(7, field.shown(7, [0.1, -0.3]));
        assert!((x - 0.1).abs() < 1e-5 && (y + 0.3).abs() < 1e-5);
    }
}
