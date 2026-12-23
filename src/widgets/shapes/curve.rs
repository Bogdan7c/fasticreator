//! Кривая через точки: слева направо вход, снизу вверх выход.
use super::{Gesture, ShapeEdit, gesture, hold, paint_handle, sense};
use crate::{
    config::AppConfig,
    theme::shape::SMALL_RADIUS,
    widgets::{chrome::report_button_accessibility, control::Availability},
};
use effect_catalog::{Curve, Span};
use egui::{Pos2, Rect, Shape, Stroke, Ui, Vec2};

const HEIGHT: f32 = 148.0;
/// Поле вокруг графика: точка на самом краю остаётся видна.
const MARGIN: f32 = 8.0;
const DRAWN_POINTS: usize = 96;
/// Больше точек на такой площади не различить.
const MOST_POINTS: usize = 16;
/// Ближе друг к другу точки не сходятся: ход между ними стал бы скачком.
const GAP: f32 = 0.01;
const HINT: &str = "Click to add a point, right-click a point to remove it";

pub fn curve_points(
    ui: &mut Ui,
    label: &str,
    curve: &Curve,
    limits: Span,
    availability: Availability,
    config: &AppConfig,
) -> ShapeEdit<Curve> {
    let theme = &config.theme;
    let size = Vec2::new(ui.available_width(), HEIGHT);
    let (place, response) = ui.allocate_exact_size(size, sense(availability));
    report_button_accessibility(&response, availability, label);
    let plot = Plot {
        area: place.shrink(MARGIN),
        limits,
    };
    let points: Vec<Pos2> = curve.points().iter().map(|at| plot.shown(*at)).collect();
    let changed = match gesture(ui, &response, &points) {
        Some(Gesture::Move { index, to }) => moved(curve, index, plot.value(to)),
        Some(Gesture::Add(at)) => added(curve, plot.value(at)).map(|(curve, index)| {
            hold(ui, &response, index);
            curve
        }),
        Some(Gesture::Remove(index)) => removed(curve, index),
        Some(Gesture::Take(_)) | None => None,
    };

    let painter = ui.painter_at(place);
    painter.rect_filled(place, SMALL_RADIUS, theme.lane_bg);
    let line = Stroke::new(1.0, theme.border_control);
    for quarter in 0..=4 {
        let share = quarter as f32 / 4.0;
        let corner = plot.area.lerp_inside(Vec2::splat(share));
        painter.hline(plot.area.x_range(), corner.y, line);
        painter.vline(corner.x, plot.area.y_range(), line);
    }
    let drawn = (0..=DRAWN_POINTS).map(|step| {
        let x = step as f32 / DRAWN_POINTS as f32;
        plot.shown([x, curve.value_at(x)])
    });
    painter.add(Shape::line(drawn.collect(), Stroke::new(1.5, theme.accent)));
    for point in points {
        paint_handle(&painter, point, response.hover_pos(), theme);
    }
    ShapeEdit {
        changed,
        response: response.on_hover_text(HINT),
    }
}

/// Перевод между значениями и точками экрана.
struct Plot {
    area: Rect,
    limits: Span,
}

impl Plot {
    fn shown(&self, [x, y]: [f32; 2]) -> Pos2 {
        let rise = (y - self.limits.least) / (self.limits.most - self.limits.least);
        Pos2::new(
            self.area.left() + self.area.width() * x,
            self.area.bottom() - self.area.height() * rise,
        )
    }

    fn value(&self, at: Pos2) -> [f32; 2] {
        let x = (at.x - self.area.left()) / self.area.width();
        let rise = (self.area.bottom() - at.y) / self.area.height();
        let y = self.limits.least + (self.limits.most - self.limits.least) * rise;
        [x.clamp(0.0, 1.0), self.limits.clamp(y)]
    }
}

/// Соседей точка не обгоняет: у каждого входа выход один.
fn moved(curve: &Curve, index: usize, [x, y]: [f32; 2]) -> Option<Curve> {
    let mut points = curve.points().to_vec();
    let left = index
        .checked_sub(1)
        .map_or(0.0, |left| points[left][0] + GAP);
    let right = points.get(index + 1).map_or(1.0, |right| right[0] - GAP);
    // Точки, поставленные вплотную в файле, двигаются только вверх и вниз.
    let x = if left <= right {
        x.clamp(left, right)
    } else {
        points.get(index)?[0]
    };
    *points.get_mut(index)? = [x, y];
    Curve::new(points).filter(|next| next != curve)
}

/// Кривая с новой точкой и номер этой точки. `None` — точек уже много или рядом стоит другая.
fn added(curve: &Curve, at: [f32; 2]) -> Option<(Curve, usize)> {
    let mut points = curve.points().to_vec();
    let is_crowded = points.iter().any(|point| (point[0] - at[0]).abs() < GAP);
    if points.len() >= MOST_POINTS || is_crowded {
        return None;
    }
    let index = points.partition_point(|point| point[0] < at[0]);
    points.insert(index, at);
    Some((Curve::new(points)?, index))
}

/// Последние две точки остаются: без них кривой нет.
fn removed(curve: &Curve, index: usize) -> Option<Curve> {
    let mut points = curve.points().to_vec();
    if index < points.len() {
        points.remove(index);
    }
    Curve::new(points)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(points: &[[f32; 2]]) -> Curve {
        Curve::new(points.to_vec()).unwrap()
    }

    #[test]
    fn a_point_is_added_moved_between_its_neighbours_and_removed() {
        let line = curve(&[[0.0, 0.0], [1.0, 1.0]]);
        let (bent, index) = added(&line, [0.5, 0.8]).unwrap();
        assert_eq!((bent.points()[1], index), ([0.5, 0.8], 1));
        assert_eq!(added(&bent, [0.505, 0.1]), None, "рядом уже стоит точка");
        let far = moved(&bent, 1, [7.0, 0.3]).unwrap();
        assert_eq!(far.points()[1], [1.0 - GAP, 0.3], "соседа не обгоняет");
        assert_eq!(moved(&bent, 1, [0.5, 0.8]), None, "ничего не изменилось");
        assert_eq!(removed(&bent, 1), Some(line.clone()));
        assert_eq!(removed(&line, 0), None);
    }

    #[test]
    fn a_point_stays_under_the_mouse() {
        let plot = Plot {
            area: Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(200.0, 100.0)),
            limits: Span::new(-1.0, 1.0).unwrap(),
        };
        let [x, y] = plot.value(plot.shown([0.25, -0.5]));
        assert!((x - 0.25).abs() < 1e-5 && (y + 0.5).abs() < 1e-5);
        assert_eq!(plot.value(Pos2::new(-900.0, -900.0)), [0.0, 1.0]);
    }
}
