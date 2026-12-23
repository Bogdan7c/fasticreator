//! Кривая через точки: слева направо вход, снизу вверх выход.
use super::{Gesture, ShapeEdit, backdrop::paint_axis, gesture, hint, hold, paint_handle, sense};
use crate::{
    config::AppConfig,
    theme::shape::SMALL_RADIUS,
    widgets::{chrome::report_button_accessibility, control::Availability},
};
use effect_catalog::{Curve, CurveAxis, CurveEnds, Span};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2};

/// Высота графика «вход — выход» и графика отклонений от середины: таких рядом стоит несколько.
const HEIGHT: f32 = 148.0;
const LOW_HEIGHT: f32 = 84.0;
/// Поле вокруг графика: точка на самом краю остаётся видна.
const MARGIN: f32 = 8.0;
const DRAWN_POINTS: usize = 96;
/// Насколько видны соседние кривые того же графика.
const BEHIND: f32 = 0.55;
/// Больше точек на такой площади не различить.
const MOST_POINTS: usize = 16;
/// Ближе друг к другу точки не сходятся: ход между ними стал бы скачком.
const GAP: f32 = 0.01;
const HINT: &str = "Click to add a point, right-click a point to remove it";

/// Как показать кривую.
pub struct CurveView<'a> {
    pub label: &'a str,
    pub curve: &'a Curve,
    /// Кривая, которая ничего не меняет: по ней видно, что и насколько сдвинуто.
    pub at_rest: &'a Curve,
    pub limits: Span,
    pub axis: CurveAxis,
    /// Цвет линии. `None` — цвет акцента.
    pub color: Option<Color32>,
    /// Другие кривые того же графика. Они видны, но не двигаются.
    pub behind: &'a [(Curve, Option<Color32>)],
}

pub fn curve_points(
    ui: &mut Ui,
    view: &CurveView<'_>,
    availability: Availability,
    config: &AppConfig,
) -> ShapeEdit<Curve> {
    let CurveView {
        label,
        curve,
        limits,
        ..
    } = *view;
    let theme = &config.theme;
    // Кривая вокруг нуля показывает отклонение, и ей хватает низкого графика.
    let is_low = limits.least < 0.0;
    let height = if is_low { LOW_HEIGHT } else { HEIGHT };
    let size = Vec2::new(ui.available_width(), height);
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
    paint_axis(&painter, plot.area, view.axis, theme);
    if !is_low {
        let line = Stroke::new(1.0, theme.border_control);
        for quarter in 0..=4 {
            let share = quarter as f32 / 4.0;
            let corner = plot.area.lerp_inside(Vec2::splat(share));
            painter.hline(plot.area.x_range(), corner.y, line);
            painter.vline(corner.x, plot.area.y_range(), line);
        }
    }
    plot.line(
        &painter,
        view.at_rest,
        Stroke::new(1.0, theme.text_disabled),
    );
    for (other, color) in view.behind {
        let color = color.unwrap_or(theme.text_secondary);
        plot.line(
            &painter,
            other,
            Stroke::new(1.0, color.gamma_multiply(BEHIND)),
        );
    }
    let color = view.color.unwrap_or(theme.accent);
    plot.line(&painter, curve, Stroke::new(1.5, color));
    for point in points {
        paint_handle(&painter, point, response.hover_pos(), theme);
    }
    ShapeEdit {
        changed,
        response: hint(response, curve == view.at_rest, HINT),
    }
}

/// Перевод между значениями и точками экрана.
struct Plot {
    area: Rect,
    limits: Span,
}

impl Plot {
    fn line(&self, painter: &Painter, curve: &Curve, stroke: Stroke) {
        let drawn = (0..=DRAWN_POINTS).map(|step| {
            let x = step as f32 / DRAWN_POINTS as f32;
            self.shown([x, curve.value_at(x)])
        });
        painter.add(Shape::line(drawn.collect(), stroke));
    }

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
    let edge = match curve.ends() {
        CurveEnds::Open => 1.0,
        // Единица замкнутой кривой — это снова ноль.
        CurveEnds::Joined => 1.0 - GAP,
    };
    let right = points.get(index + 1).map_or(edge, |right| right[0] - GAP);
    // Точки, поставленные вплотную в файле, двигаются только вверх и вниз.
    let x = if left <= right {
        x.clamp(left, right)
    } else {
        points.get(index)?[0]
    };
    *points.get_mut(index)? = [x, y];
    curve.with_points(points).filter(|next| next != curve)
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
    Some((curve.with_points(points)?, index))
}

/// Последние две точки остаются: без них кривой нет.
fn removed(curve: &Curve, index: usize) -> Option<Curve> {
    let mut points = curve.points().to_vec();
    if index < points.len() {
        points.remove(index);
    }
    curve.with_points(points)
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
    fn a_curve_around_the_hues_stays_joined() {
        let calm = vec![[0.0, 0.0], [0.5, 0.0]];
        let calm = Curve::with_ends(calm, CurveEnds::Joined).unwrap();
        let (bent, index) = added(&calm, [0.8, 0.3]).unwrap();
        let far = moved(&bent, index, [4.0, 0.3]).unwrap();
        assert_eq!(far.points()[2], [1.0 - GAP, 0.3]);
        assert_eq!(removed(&far, 2), Some(calm));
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
