//! График плавности: как значение идёт от одного ключа к следующему.
//!
//! Слева направо время, снизу вверх путь. Две точки тянут кривую: первая задаёт начало хода,
//! вторая — его конец. Точку можно вывести за край: тогда значение проскочит цель и вернётся.

use crate::config::AppConfig;
use crate::model::keyframe::{Curve, CurveHandle, Easing, Spring};
use egui::{Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType};

const HEIGHT: f32 = 148.0;
/// Поле вокруг графика: точка, вытянутая за край, остаётся видна.
const SIDE_MARGIN: f32 = 14.0;
/// На сколько путей кривая вправе проскочить начало или цель.
const OVERSHOOT: Spare = Spare {
    below: 0.5,
    above: 0.5,
};
const HANDLE_RADIUS: f32 = 5.0;
const HANDLE_HIT: f32 = 20.0;
/// То же для пружины: у неё первый перелёт бывает выше, а ниже начала она не уходит.
const SPRING_SPARE: Spare = Spare {
    below: 0.1,
    above: 0.9,
};

/// Что произошло с графиком за кадр.
pub struct CurveEdit {
    /// Новый ход, если точку сдвинули.
    pub changed: Option<Easing>,
    /// Точки, за которые его тянут: у кривой две, у пружины одна.
    pub handles: Vec<Response>,
}

/// Рисует график хода. У пружины тянут вершину первого перелёта: выше — сильнее отскок. У скачка точек нет, но потянуть за любую из них можно: ход станет
/// кривой с того места, где её взяли.
pub fn curve_editor(ui: &mut Ui, easing: Easing, width: f32, config: &AppConfig) -> CurveEdit {
    let (place, _) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), Sense::hover());
    let spare = match easing {
        Easing::Spring(_) => SPRING_SPARE,
        Easing::Hold | Easing::Curve(_) => OVERSHOOT,
    };
    let plot = Plot::inside(place, spare);
    let theme = &config.theme;
    let painter = ui.painter_at(place);
    painter.rect_filled(place, crate::theme::shape::SMALL_RADIUS, theme.lane_bg);
    let grid = Stroke::new(1.0, theme.border_control);
    for level in [0.0, 1.0] {
        painter.hline(plot.area.x_range(), plot.point(0.0, level).y, grid);
        painter.vline(plot.point(level, 0.0).x, plot.unit_range(), grid);
    }

    let detail = easing.detail();
    let points = (0..=detail).map(|step| {
        let time = step as f32 / detail as f32;
        plot.point(time, easing.progress(f64::from(time)) as f32)
    });
    painter.add(Shape::line(
        points.collect(),
        Stroke::new(2.0, theme.accent),
    ));

    // Точка с подписью `name`. Отдаёт место, куда её тянут.
    let handle = |name: &str, anchor: Pos2, center: Pos2| {
        let hit = Rect::from_center_size(center, Vec2::splat(HANDLE_HIT));
        let response = ui.interact(hit, ui.make_persistent_id(name), Sense::drag());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::DragValue, true, name));
        let pointer = response.interact_pointer_pos();
        let pulled = pointer.filter(|_| response.dragged());
        let color = if response.hovered() || response.dragged() {
            theme.accent
        } else {
            theme.text_primary
        };
        painter.line_segment([anchor, center], Stroke::new(1.0, theme.text_secondary));
        painter.circle_filled(center, HANDLE_RADIUS, color);
        (response.on_hover_cursor(egui::CursorIcon::Grab), pulled)
    };
    let curve = match easing {
        Easing::Curve(curve) => curve,
        Easing::Hold => Curve::STRAIGHT,
        // Куску разрезанной пружины отскок не поправить: его вершина бывает в другом клипе.
        Easing::Spring(spring) if !spring.is_whole() => {
            return CurveEdit {
                changed: None,
                handles: Vec::new(),
            };
        }
        Easing::Spring(spring) => {
            let time = spring.peak() as f32;
            let place = plot.point(time, 1.0 + spring.bounce());
            let (response, pulled) = handle("Spring bounce", plot.point(time, 1.0), place);
            let pulled = pulled.and_then(|pointer| Spring::new(plot.value_at(pointer) - 1.0));
            return CurveEdit {
                changed: pulled.filter(|next| *next != spring).map(Easing::Spring),
                handles: vec![response],
            };
        }
    };
    let mut next = curve;
    let mut handles = Vec::with_capacity(2);
    for (name, corner, value) in [
        ("Curve start handle", 0.0, &mut next.start),
        ("Curve finish handle", 1.0, &mut next.finish),
    ] {
        let center = plot.point(value.time(), value.value());
        let (response, pulled) = handle(name, plot.point(corner, corner), center);
        if let Some(moved) = pulled.and_then(|pointer| plot.handle_at(pointer)) {
            *value = moved;
        }
        handles.push(response);
    }
    CurveEdit {
        changed: (next != curve).then_some(Easing::Curve(next)),
        handles,
    }
}

/// Запас высоты под проскок, в путях.
#[derive(Debug, Clone, Copy)]
struct Spare {
    below: f32,
    above: f32,
}

/// Перевод между долями отрезка и точками экрана.
struct Plot {
    area: Rect,
    spare: Spare,
}

impl Plot {
    fn inside(place: Rect, spare: Spare) -> Self {
        Self {
            area: place.shrink2(Vec2::splat(SIDE_MARGIN)),
            spare,
        }
    }

    /// Высота одного пути: остальное место занято запасом на проскок.
    fn unit(&self) -> f32 {
        self.area.height() / (1.0 + self.spare.below + self.spare.above)
    }

    fn point(&self, time: f32, value: f32) -> Pos2 {
        Pos2::new(
            self.area.left() + self.area.width() * time,
            self.area.bottom() - self.unit() * (value + self.spare.below),
        )
    }

    fn unit_range(&self) -> egui::Rangef {
        egui::Rangef::new(self.point(0.0, 1.0).y, self.point(0.0, 0.0).y)
    }

    fn handle_at(&self, pointer: Pos2) -> Option<CurveHandle> {
        let time = (pointer.x - self.area.left()) / self.area.width();
        CurveHandle::new(time, self.value_at(pointer))
    }

    fn value_at(&self, pointer: Pos2) -> f32 {
        let value = (self.area.bottom() - pointer.y) / self.unit() - self.spare.below;
        value.clamp(-self.spare.below, 1.0 + self.spare.above)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_stays_under_the_pointer_and_inside_the_graph() {
        let plot = Plot::inside(
            Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, HEIGHT)),
            OVERSHOOT,
        );
        let handle = plot.handle_at(plot.point(0.25, 0.75)).unwrap();
        assert!((handle.time() - 0.25).abs() < 1e-4 && (handle.value() - 0.75).abs() < 1e-4);
        let far = plot.handle_at(Pos2::new(-900.0, -900.0)).unwrap();
        assert_eq!((far.time(), far.value()), (0.0, 1.0 + OVERSHOOT.above));
    }
}
