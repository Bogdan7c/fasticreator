//! Скруглённые углы поверхности панели: пассивный painter без hitbox, документа и состояния.
//!
//! Поверхность панели рисуется прямоугольником, а её содержимое (шапки, фоны полос, карточки)
//! рисует собственные квадратные углы. egui умеет обрезать рисование только прямоугольником,
//! поэтому скруглить угол «изнутри» нельзя. Вместо этого поверх готовой панели закрашиваем
//! четыре узких «уголка» между квадратным углом и дугой цветом фона окна. Так скругление
//! получают все панели и любое их содержимое, а панелям не нужно знать о радиусе.

use egui::epaint::Mesh;
use egui::{Color32, Painter, Pos2, Rect, Shape};

/// Число отрезков на дугу угла: при радиусе порядка 6px ошибка хорды меньше сотой доли пикселя.
const ARC_SEGMENTS: usize = 24;

/// Какой угол поверхности закрашивается.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    /// Левый верхний угол.
    TopLeft,
    /// Правый верхний угол.
    TopRight,
    /// Левый нижний угол.
    BottomLeft,
    /// Правый нижний угол.
    BottomRight,
}

impl Corner {
    /// Все четыре угла в стабильном порядке.
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    /// Направление от угла внутрь поверхности по каждой оси: +1 вправо/вниз, −1 влево/вверх.
    fn inward(self) -> (f32, f32) {
        match self {
            Self::TopLeft => (1.0, 1.0),
            Self::TopRight => (-1.0, 1.0),
            Self::BottomLeft => (1.0, -1.0),
            Self::BottomRight => (-1.0, -1.0),
        }
    }

    /// Точка самого угла прямоугольника.
    fn point(self, surface: Rect) -> Pos2 {
        match self {
            Self::TopLeft => surface.left_top(),
            Self::TopRight => surface.right_top(),
            Self::BottomLeft => surface.left_bottom(),
            Self::BottomRight => surface.right_bottom(),
        }
    }
}

/// Закрашивает четыре угла поверхности цветом фона, оставляя панель со скруглением `radius`.
///
/// Рисовать нужно после содержимого панели и до окон-слоёв выше (меню, подсказок): маска
/// закрывает только углы, остальная панель не затрагивается.
pub fn paint_corner_masks(painter: &Painter, surface: Rect, radius: f32, background: Color32) {
    for corner in Corner::ALL {
        let triangles = corner_mask_triangles(surface, corner, radius);
        if triangles.is_empty() {
            continue;
        }
        let mut mesh = Mesh::default();
        for [first, second, third] in triangles {
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(first, background);
            mesh.colored_vertex(second, background);
            mesh.colored_vertex(third, background);
            mesh.add_triangle(base, base + 1, base + 2);
        }
        painter.add(Shape::mesh(mesh));
    }
}

/// Треугольники «уголка» между квадратным углом поверхности и дугой скругления.
///
/// Чистая геометрия без рисования: её проверяют тесты без окна. Радиус ограничивается
/// половиной меньшей стороны поверхности, иначе противоположные дуги пересеклись бы.
/// Нулевой, отрицательный и нечисловой радиус, как и пустая поверхность, дают пустой список.
pub fn corner_mask_triangles(surface: Rect, corner: Corner, radius: f32) -> Vec<[Pos2; 3]> {
    if !surface.is_positive() || !radius.is_finite() || radius <= 0.0 {
        return Vec::new();
    }
    let radius = radius
        .min(surface.width() / 2.0)
        .min(surface.height() / 2.0);
    let (inward_x, inward_y) = corner.inward();
    let apex = corner.point(surface);
    // Центр дуги отстоит от угла на радиус внутрь по обеим осям.
    let center = Pos2::new(apex.x + inward_x * radius, apex.y + inward_y * radius);
    // Дуга идёт от точки на одной стороне к точке на другой: вектор от центра к этим точкам
    // направлен на «угол», поэтому обе координаты берутся с противоположным знаком.
    let arc_point = |index: usize| {
        let angle = std::f32::consts::FRAC_PI_2 * index as f32 / ARC_SEGMENTS as f32;
        Pos2::new(
            center.x - inward_x * radius * angle.sin(),
            center.y - inward_y * radius * angle.cos(),
        )
    };
    // Веер из вершины-угла: каждый треугольник опирается на соседние точки дуги.
    (0..ARC_SEGMENTS)
        .map(|index| [apex, arc_point(index), arc_point(index + 1)])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Площадь треугольника по трём вершинам.
    fn area([a, b, c]: [Pos2; 3]) -> f32 {
        ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs() / 2.0
    }

    /// Суммарная площадь уголка.
    fn total_area(triangles: &[[Pos2; 3]]) -> f32 {
        triangles.iter().copied().map(area).sum()
    }

    fn surface() -> Rect {
        Rect::from_min_size(Pos2::new(9.0, 36.0), egui::vec2(398.0, 396.0))
    }

    /// Площадь уголка равна площади квадрата радиуса без четверти круга.
    #[test]
    fn every_corner_covers_the_gap_between_square_and_arc() {
        let radius = 6.0_f32;
        let expected = radius * radius * (1.0 - std::f32::consts::FRAC_PI_4);
        for corner in Corner::ALL {
            let actual = total_area(&corner_mask_triangles(surface(), corner, radius));
            // Хорды вписаны в дугу, поэтому площадь чуть больше точной; допуск — процент.
            assert!(
                (actual - expected).abs() / expected < 0.02,
                "{corner:?}: {actual} против {expected}"
            );
        }
    }

    /// Уголок лежит внутри квадрата радиуса у своего угла и не заходит на остальную панель.
    #[test]
    fn mask_stays_inside_its_corner_square() {
        let radius = 6.0;
        let bounds = surface();
        for corner in Corner::ALL {
            let square = Rect::from_two_pos(
                corner.point(bounds),
                corner.point(bounds)
                    + egui::vec2(corner.inward().0 * radius, corner.inward().1 * radius),
            )
            .expand(0.001);
            for vertex in corner_mask_triangles(bounds, corner, radius)
                .into_iter()
                .flatten()
            {
                assert!(
                    square.contains(vertex),
                    "{corner:?}: {vertex:?} вне {square:?}"
                );
            }
        }
    }

    /// Без радиуса, с нечисловым радиусом или на пустой поверхности рисовать нечего.
    #[test]
    fn degenerate_input_paints_nothing() {
        for radius in [0.0, -3.0, f32::NAN, f32::INFINITY] {
            assert!(corner_mask_triangles(surface(), Corner::TopLeft, radius).is_empty());
        }
        assert!(corner_mask_triangles(Rect::NOTHING, Corner::TopLeft, 6.0).is_empty());
    }

    /// Радиус больше половины стороны не пересекает противоположные дуги.
    #[test]
    fn oversized_radius_is_clamped_to_half_of_the_short_side() {
        let thin = Rect::from_min_size(Pos2::ZERO, egui::vec2(100.0, 10.0));
        let triangles = corner_mask_triangles(thin, Corner::TopLeft, 50.0);
        let reach = triangles
            .into_iter()
            .flatten()
            .map(|vertex| vertex.y)
            .fold(0.0_f32, f32::max);
        assert!(
            reach <= 5.0 + 0.001,
            "уголок вышел за половину высоты: {reach}"
        );
    }
}
