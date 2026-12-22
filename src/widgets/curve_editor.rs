//! График плавности: как значение идёт от одного ключа к следующему.
//!
//! Слева направо время, снизу вверх путь. Две точки тянут кривую: первая задаёт начало хода,
//! вторая — его конец. Точку можно вывести за край: тогда значение проскочит цель и вернётся.

use crate::config::AppConfig;
use crate::model::keyframe::{Curve, CurveHandle, Easing, EasingPreset};
use egui::{Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType};

const HEIGHT: f32 = 148.0;
/// Поле вокруг графика: точка, вытянутая за край, остаётся видна.
const SIDE_MARGIN: f32 = 14.0;
/// На сколько путей кривая вправе проскочить начало или цель.
const OVERSHOOT: f32 = 0.5;
const HANDLE_RADIUS: f32 = 5.0;
const HANDLE_HIT: f32 = 20.0;
const CURVE_POINTS: u32 = 48;

/// Что произошло с графиком за кадр.
pub struct CurveEdit {
    /// Новый ход, если точку сдвинули.
    pub changed: Option<Easing>,
    pub start: Response,
    pub finish: Response,
}

/// Рисует график хода. У скачка точек нет, но потянуть за любую из них можно: ход станет
/// кривой с того места, где её взяли.
pub fn curve_editor(ui: &mut Ui, easing: Easing, width: f32, config: &AppConfig) -> CurveEdit {
    let (place, _) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), Sense::hover());
    let plot = Plot::inside(place);
    let theme = &config.theme;
    let painter = ui.painter_at(place);
    painter.rect_filled(place, crate::theme::shape::SMALL_RADIUS, theme.lane_bg);
    let grid = Stroke::new(1.0, theme.border_control);
    for level in [0.0, 1.0] {
        painter.hline(plot.area.x_range(), plot.point(0.0, level).y, grid);
        painter.vline(plot.point(level, 0.0).x, plot.unit_range(), grid);
    }

    let curve = match easing {
        Easing::Curve(curve) => curve,
        Easing::Hold => straight(),
    };
    let points = (0..=CURVE_POINTS).map(|step| {
        let time = step as f32 / CURVE_POINTS as f32;
        plot.point(time, easing.progress(f64::from(time)) as f32)
    });
    painter.add(Shape::line(
        points.collect(),
        Stroke::new(2.0, theme.accent),
    ));

    let mut next = curve;
    let handle = |name: &str, anchor: Pos2, value: &mut CurveHandle| {
        let center = plot.point(value.time(), value.value());
        let hit = Rect::from_center_size(center, Vec2::splat(HANDLE_HIT));
        let response = ui.interact(hit, ui.make_persistent_id(name), Sense::drag());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::DragValue, true, name));
        if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
            && let Some(moved) = plot.handle_at(pointer)
        {
            *value = moved;
        }
        let color = if response.hovered() || response.dragged() {
            theme.accent
        } else {
            theme.text_primary
        };
        painter.line_segment([anchor, center], Stroke::new(1.0, theme.text_secondary));
        painter.circle_filled(center, HANDLE_RADIUS, color);
        response.on_hover_cursor(egui::CursorIcon::Grab)
    };
    let start = handle("Curve start handle", plot.point(0.0, 0.0), &mut next.start);
    let finish = handle(
        "Curve finish handle",
        plot.point(1.0, 1.0),
        &mut next.finish,
    );
    CurveEdit {
        changed: (next != curve).then_some(Easing::Curve(next)),
        start,
        finish,
    }
}

fn straight() -> Curve {
    match EasingPreset::Linear.easing() {
        Easing::Curve(curve) => curve,
        Easing::Hold => unreachable!("ровный ход — кривая"),
    }
}

/// Перевод между долями отрезка и точками экрана.
struct Plot {
    area: Rect,
}

impl Plot {
    fn inside(place: Rect) -> Self {
        Self {
            area: place.shrink2(Vec2::splat(SIDE_MARGIN)),
        }
    }

    /// Высота одного пути: остальное место занято запасом на проскок.
    fn unit(&self) -> f32 {
        self.area.height() / (1.0 + 2.0 * OVERSHOOT)
    }

    fn point(&self, time: f32, value: f32) -> Pos2 {
        Pos2::new(
            self.area.left() + self.area.width() * time,
            self.area.bottom() - self.unit() * (value + OVERSHOOT),
        )
    }

    fn unit_range(&self) -> egui::Rangef {
        egui::Rangef::new(self.point(0.0, 1.0).y, self.point(0.0, 0.0).y)
    }

    fn handle_at(&self, pointer: Pos2) -> Option<CurveHandle> {
        let time = (pointer.x - self.area.left()) / self.area.width();
        let value = (self.area.bottom() - pointer.y) / self.unit() - OVERSHOOT;
        CurveHandle::new(time, value.clamp(-OVERSHOOT, 1.0 + OVERSHOOT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_stays_under_the_pointer_and_inside_the_graph() {
        let plot = Plot::inside(Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, HEIGHT)));
        let handle = plot.handle_at(plot.point(0.25, 0.75)).unwrap();
        assert!((handle.time() - 0.25).abs() < 1e-4 && (handle.value() - 0.75).abs() < 1e-4);
        let far = plot.handle_at(Pos2::new(-900.0, -900.0)).unwrap();
        assert_eq!((far.time(), far.value()), (0.0, 1.0 + OVERSHOOT));
    }
}
