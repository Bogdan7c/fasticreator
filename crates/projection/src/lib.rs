//! Перевод точек одной плоскости в точки другой так, как это делает камера: прямые остаются
//! прямыми, а дальний край становится короче ближнего.
//!
//! Любой такой перевод полностью задан тем, куда попали четыре угла прямоугольника. Поэтому наружу
//! крейт говорит углами, а таблица из девяти чисел нужна только для счёта и шейдеров.

/// Точка на плоскости. y растёт вниз.
pub type Point = [f64; 2];

/// Меньше такой глубины точка уходит за горизонт плоскости, и места на экране у неё нет.
const HORIZON: f64 = 1e-6;

/// Четыре угла по часовой стрелке, начиная с левого верхнего.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad(pub [Point; 4]);

impl Quad {
    /// Прямой прямоугольник с серединой в `center`.
    pub fn upright(center: Point, size: Point) -> Self {
        let [x, y] = [size[0] / 2.0, size[1] / 2.0];
        Self(
            [[-x, -y], [x, -y], [x, y], [-x, y]]
                .map(|corner| [center[0] + corner[0], center[1] + corner[1]]),
        )
    }

    pub fn map(self, change: impl FnMut(Point) -> Point) -> Self {
        Self(self.0.map(change))
    }

    /// Удвоенные площади углов: у выпуклой фигуры, которую видно с лица, все больше нуля.
    fn turns(&self) -> [f64; 4] {
        std::array::from_fn(|index| {
            let [before, here, after] = [0, 1, 2].map(|step| self.0[(index + step) % 4]);
            let (first, second) = (apart(before, here), apart(here, after));
            first[0] * second[1] - first[1] * second[0]
        })
    }

    /// Может ли это быть прямоугольником, на который смотрят с лицевой стороны. Перекрученные,
    /// вогнутые, вывернутые и сложенные в линию углы не подходят.
    pub fn is_visible_plane(&self) -> bool {
        let is_finite = self.0.iter().flatten().all(|number| number.is_finite());
        // Мера не зависит от того, в пикселях углы или в долях кадра.
        let longest = self.sides().into_iter().fold(0.0, f64::max);
        let least = longest * longest * 1e-6;
        is_finite && longest > 0.0 && self.turns().iter().all(|turn| *turn > least)
    }

    /// Длины сторон: верхняя, правая, нижняя, левая.
    pub fn sides(&self) -> [f64; 4] {
        std::array::from_fn(|index| {
            let [x, y] = apart(self.0[index], self.0[(index + 1) % 4]);
            x.hypot(y)
        })
    }

    pub fn area(&self) -> f64 {
        let [a, b, c, d] = self.0;
        let (first, second) = (apart(a, c), apart(b, d));
        (first[0] * second[1] - first[1] * second[0]).abs() / 2.0
    }
}

/// Перевод плоскости в плоскость.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    /// Первые две строки — место, умноженное на глубину, третья — сама глубина.
    rows: [[f64; 3]; 3],
}

impl Projection {
    /// Всё остаётся на месте.
    pub const STILL: Self = Self {
        rows: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    pub const fn from_rows(rows: [[f64; 3]; 3]) -> Self {
        Self { rows }
    }

    pub const fn rows(&self) -> [[f64; 3]; 3] {
        self.rows
    }

    /// Единичный квадрат → четырёхугольник. `None` — прямоугольник так выглядеть не может.
    fn from_unit_square(quad: &Quad) -> Option<Self> {
        if !quad.is_visible_plane() {
            return None;
        }
        let [a, b, c, d] = quad.0;
        // Насколько фигура отличается от параллелограмма: у него глубина всюду одна.
        let bend = [0, 1].map(|axis| a[axis] - b[axis] + c[axis] - d[axis]);
        let (right, bottom) = (apart(c, b), apart(c, d));
        let area = right[0] * bottom[1] - right[1] * bottom[0];
        let along = (bend[0] * bottom[1] - bend[1] * bottom[0]) / area;
        let down = (right[0] * bend[1] - right[1] * bend[0]) / area;
        let row = |axis: usize| {
            [
                b[axis] - a[axis] + along * b[axis],
                d[axis] - a[axis] + down * d[axis],
                a[axis],
            ]
        };
        Some(Self {
            rows: [row(0), row(1), [along, down, 1.0]],
        })
    }

    /// Перевод, который ставит углы `from` в углы `to`.
    pub fn between(from: &Quad, to: &Quad) -> Option<Self> {
        let into_square = Self::from_unit_square(from)?.back()?;
        Some(into_square.then(&Self::from_unit_square(to)?))
    }

    /// Насколько далеко точка от камеры. Ноль и меньше — за горизонтом.
    pub fn depth(&self, [x, y]: Point) -> f64 {
        let [across, down, whole] = self.rows[2];
        across * x + down * y + whole
    }

    /// `None` — точка за горизонтом.
    pub fn apply(&self, point: Point) -> Option<Point> {
        let depth = self.depth(point);
        let [x, y] = point;
        let along = |row: [f64; 3]| (row[0] * x + row[1] * y + row[2]) / depth;
        (depth > HORIZON).then(|| [along(self.rows[0]), along(self.rows[1])])
    }

    /// Куда и насколько сдвигается образ точки, если её саму сдвинуть на единицу вправо и на
    /// единицу вниз. `None` — точка за горизонтом.
    pub fn arrows(&self, point: Point) -> Option<[Point; 2]> {
        let place = self.apply(point)?;
        let depth = self.depth(point);
        let arrow = |part: usize| {
            [0, 1].map(|axis| (self.rows[axis][part] - place[axis] * self.rows[2][part]) / depth)
        };
        Some([arrow(0), arrow(1)])
    }

    /// Во сколько раз рядом с точкой вытягивается то направление, которое вытягивается сильнее
    /// всех. `None` — точка за горизонтом.
    pub fn growth(&self, point: Point) -> Option<f64> {
        let [[a, b], [c, d]] = self.arrows(point)?;
        // Большая полуось эллипса, в который превращается крошечный кружок вокруг точки.
        let turned = (a + d).hypot(b - c);
        let mirrored = (a - d).hypot(b + c);
        Some((turned + mirrored) / 2.0)
    }

    /// `None` — хотя бы один угол за горизонтом.
    pub fn apply_quad(&self, quad: &Quad) -> Option<Quad> {
        let [a, b, c, d] = quad.0;
        Some(Quad([
            self.apply(a)?,
            self.apply(b)?,
            self.apply(c)?,
            self.apply(d)?,
        ]))
    }

    /// Сначала этот перевод, затем `next`.
    #[must_use]
    pub fn then(&self, next: &Self) -> Self {
        let own = &self.rows;
        Self {
            rows: next.rows.map(|row| {
                [0, 1, 2].map(|part| {
                    row[0] * own[0][part] + row[1] * own[1][part] + row[2] * own[2][part]
                })
            }),
        }
    }

    /// Обратный перевод. `None` — плоскость сложилась в линию.
    pub fn back(&self) -> Option<Self> {
        let [a, b, c] = self.rows;
        let cross = |first: [f64; 3], second: [f64; 3]| {
            [
                first[1] * second[2] - first[2] * second[1],
                first[2] * second[0] - first[0] * second[2],
                first[0] * second[1] - first[1] * second[0],
            ]
        };
        let columns = [cross(b, c), cross(c, a), cross(a, b)];
        let volume = a[0] * columns[0][0] + a[1] * columns[0][1] + a[2] * columns[0][2];
        if !volume.is_normal() {
            return None;
        }
        Some(Self {
            rows: std::array::from_fn(|row| columns.map(|column| column[row] / volume)),
        })
    }
}

/// Стрелка от первой точки ко второй.
fn apart(from: Point, to: Point) -> Point {
    [to[0] - from[0], to[1] - from[1]]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const TILTED: Quad = Quad([[10.0, 20.0], [110.0, 40.0], [105.0, 90.0], [15.0, 130.0]]);

    fn near(first: Point, second: Point) -> bool {
        let [x, y] = apart(first, second);
        x.hypot(y) < 1e-6
    }

    #[test]
    fn corners_land_exactly_where_they_were_sent() {
        let flat = Quad::upright([50.0, 50.0], [80.0, 40.0]);
        let there = Projection::between(&flat, &TILTED).unwrap();
        let shown = there.apply_quad(&flat).unwrap();
        assert!(
            shown.0.iter().zip(TILTED.0).all(|(a, b)| near(*a, b)),
            "{shown:?}"
        );
        let point = [61.0, 47.0];
        let home = there.back().unwrap().apply(there.apply(point).unwrap());
        assert!(near(home.unwrap(), point));
    }

    #[test]
    fn the_middle_of_a_tilted_plane_is_where_its_diagonals_cross() {
        let flat = Quad::upright([0.0, 0.0], [2.0, 2.0]);
        let there = Projection::between(&flat, &TILTED).unwrap();
        let [x, y] = there.apply([0.0, 0.0]).unwrap();
        for (from, to) in [(0, 2), (1, 3)] {
            let (from, to) = (TILTED.0[from], TILTED.0[to]);
            let along = apart(from, to);
            let off = (x - from[0]) * along[1] - (y - from[1]) * along[0];
            assert!(off.abs() < 1e-6, "середина на диагонали");
        }
        // Правый край короче, значит, дальше: середина сдвинута к нему.
        assert!(x > 60.0, "{x}");
        assert!(there.depth([1.0, 0.0]) > there.depth([-1.0, 0.0]));
    }

    #[test]
    fn two_steps_equal_one() {
        let flat = Quad::upright([3.0, -4.0], [10.0, 6.0]);
        let first = Projection::between(&flat, &TILTED).unwrap();
        let last = Quad([[0.0, 0.0], [50.0, 5.0], [60.0, 70.0], [-5.0, 60.0]]);
        let second = Projection::between(&TILTED, &last).unwrap();
        let both = first.then(&second);
        let point = [5.0, -3.0];
        let one_by_one = second.apply(first.apply(point).unwrap()).unwrap();
        assert!(near(both.apply(point).unwrap(), one_by_one));
    }

    #[test]
    fn impossible_shapes_are_refused() {
        let flat = Quad::upright([0.0, 0.0], [2.0, 2.0]);
        let [a, b, c, d] = TILTED.0;
        let impossible = [
            Quad([b, a, d, c]),
            Quad([a, c, b, d]),
            Quad([a, b, [30.0, 40.0], d]),
            Quad([a, a, a, a]),
            Quad([[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [3.0, 0.0]]),
            Quad([[f64::NAN, 0.0], b, c, d]),
        ];
        for quad in impossible {
            assert!(!quad.is_visible_plane(), "{quad:?}");
            assert_eq!(Projection::between(&flat, &quad), None, "{quad:?}");
        }
    }

    #[test]
    fn growth_is_measured_where_the_plane_is() {
        let stretched = Projection::from_rows([[0.0, -3.0, 5.0], [2.0, 0.0, 1.0], [0.0, 0.0, 1.0]]);
        assert!((stretched.growth([7.0, 8.0]).unwrap() - 3.0).abs() < 1e-9);
        let flat = Quad::upright([0.0, 0.0], [2.0, 2.0]);
        let there = Projection::between(&flat, &TILTED).unwrap();
        // Стрелки совпадают с настоящим сдвигом крошечного шага.
        let point = [0.3, -0.2];
        let [across, _] = there.arrows(point).unwrap();
        let moved = there.apply([point[0] + 1e-6, point[1]]).unwrap();
        let known = apart(there.apply(point).unwrap(), moved);
        assert!((known[0] / 1e-6 - across[0]).abs() < 1e-3);
        assert!((known[1] / 1e-6 - across[1]).abs() < 1e-3);
        // Левый край ближе к камере, поэтому крупнее.
        assert!(there.growth([-1.0, 0.0]) > there.growth([1.0, 0.0]));
    }

    #[test]
    fn a_point_beyond_the_horizon_has_no_place() {
        let flat = Quad::upright([0.0, 0.0], [2.0, 2.0]);
        let there = Projection::between(&flat, &TILTED).unwrap();
        let [across, down, whole] = there.rows()[2];
        // Точка, в которой глубина ровно ноль, и ещё одна за ней.
        let square = across * across + down * down;
        let edge = [-whole * across / square, -whole * down / square];
        assert_eq!(there.apply(edge), None);
        assert_eq!(there.apply([edge[0] * 2.0, edge[1] * 2.0]), None);
    }
}
