//! Чужая фигура, по которой встают копии и с которой летят частицы.
use super::MOST_COPIES;

/// Чужая фигура или линия отрезками, в точках клипа с копиями.
#[derive(Clone, PartialEq)]
pub struct Guide {
    segments: Vec<[f32; 4]>,
    /// Длина линии от начала до конца каждого отрезка.
    reached: Vec<f32>,
    is_closed: bool,
}

/// Отрезков бывают тысячи: словами о фигуре сказано только то, что можно прочесть.
impl std::fmt::Debug for Guide {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Guide")
            .field("segments", &self.segments.len())
            .field("length", &self.length())
            .field("is_closed", &self.is_closed)
            .finish()
    }
}

impl Guide {
    /// `None` — отрезков нет или их длина не число.
    pub fn new(segments: Vec<[f32; 4]>) -> Option<Self> {
        /// Точки ближе этого — одна и та же.
        const SAME: f32 = 0.01;
        let mut whole = 0.0;
        let reached: Vec<f32> = segments
            .iter()
            .map(|[x0, y0, x1, y1]| {
                whole += (x1 - x0).hypot(y1 - y0);
                whole
            })
            .collect();
        let (first, last) = (segments.first()?, segments.last()?);
        let is_closed = (first[0] - last[2]).hypot(first[1] - last[3]) < SAME;
        (whole.is_finite() && whole > 0.0).then_some(Self {
            is_closed,
            reached,
            segments,
        })
    }

    /// Та же линия, но концы её ничем не связаны, даже если лежат в одной точке: так висит верёвка.
    #[must_use]
    pub fn opened(self) -> Self {
        Self {
            is_closed: false,
            ..self
        }
    }

    /// Та же линия там, куда её уводит плоский перевод `[a, b, c, d, e, f]`: `(a·x + b·y + e, c·x + d·y + f)`.
    /// `None` — он сжал её в точку.
    pub fn placed(&self, [a, b, c, d, e, f]: [f64; 6]) -> Option<Self> {
        let place = |x: f32, y: f32| {
            let (x, y) = (f64::from(x), f64::from(y));
            [a * x + b * y + e, c * x + d * y + f].map(|side| side as f32)
        };
        let segments = self.segments.iter().map(|[x0, y0, x1, y1]| {
            let ([x0, y0], [x1, y1]) = (place(*x0, *y0), place(*x1, *y1));
            [x0, y0, x1, y1]
        });
        let placed = Self::new(segments.collect())?;
        // Перевод не связывает концы, которые были сами по себе.
        Some(Self {
            is_closed: self.is_closed && placed.is_closed,
            ..placed
        })
    }

    pub fn segments(&self) -> &[[f32; 4]] {
        &self.segments
    }

    pub fn reached(&self) -> &[f32] {
        &self.reached
    }

    pub const fn is_closed(&self) -> bool {
        self.is_closed
    }

    fn length(&self) -> f32 {
        self.reached.last().copied().unwrap_or(0.0)
    }

    /// Левый верхний и правый нижний углы.
    pub fn bounds(&self) -> [f64; 4] {
        let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        self.segments.iter().fold(start, |known, segment| {
            let [x0, y0, x1, y1] = segment.map(f64::from);
            [
                known[0].min(x0).min(x1),
                known[1].min(y0).min(y1),
                known[2].max(x0).max(x1),
                known[3].max(y0).max(y1),
            ]
        })
    }

    pub(super) fn farthest_from(&self, [x, y]: [f64; 2]) -> f64 {
        let corners = self.segments.iter();
        let away =
            corners.map(|[at_x, at_y, ..]| (f64::from(*at_x) - x).hypot(f64::from(*at_y) - y));
        away.fold(0.0, f64::max)
    }

    /// Место на доле `share` длины и направление линии там. То же, что `along_guide` в `copies.wgsl`.
    pub(super) fn along(&self, share: f64) -> ([f64; 2], f64) {
        /// Ближе этого к концу линии доля считается единицей, как и в шейдере.
        const AT_THE_END: f64 = 1e-5;
        let share = if (share - 1.0).abs() < AT_THE_END {
            if self.is_closed { 0.0 } else { 1.0 }
        } else if (0.0..=1.0).contains(&share) {
            share
        } else {
            share - share.floor()
        };
        let wanted = share * f64::from(self.length());
        let place = self
            .reached
            .partition_point(|reached| f64::from(*reached) < wanted);
        let place = place.min(self.segments.len() - 1);
        let before = place
            .checked_sub(1)
            .map_or(0.0, |before| self.reached[before]);
        let own = f64::from(self.reached[place] - before).max(1e-6);
        let part = ((wanted - f64::from(before)) / own).clamp(0.0, 1.0);
        let [x0, y0, x1, y1] = self.segments[place].map(f64::from);
        let at = [x0 + (x1 - x0) * part, y0 + (y1 - y0) * part];
        (at, (y1 - y0).atan2(x1 - x0).to_degrees())
    }

    /// Номера клеток сетки, которые внутри фигуры стоят дальше всех: по ним видно, где кончается стена.
    pub(super) fn cells_at_the_edge(&self, spacing: [f64; 2]) -> Vec<u32> {
        const DIRECTIONS: u32 = 16;
        /// В остром углу клетка находится не сразу: столько шагов идут от него к середине.
        const STEPS: u32 = 24;
        let ([columns, rows], middle) = cells_inside(self, spacing);
        let step = spacing.map(|step| step.abs().max(LEAST_SPACING));
        let farthest = |direction: u32| {
            let angle = f64::from(direction) / f64::from(DIRECTIONS) * std::f64::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            let corners = self.segments.iter();
            let corners = corners.map(|[x, y, ..]| [f64::from(*x), f64::from(*y)]);
            corners.max_by(|one, other| {
                let reach = |[x, y]: &[f64; 2]| x * cos + y * sin;
                reach(one).total_cmp(&reach(other))
            })
        };
        let cell_inside = |corner: [f64; 2]| {
            let away = [0, 1].map(|axis| (middle[axis] - corner[axis]) / step[axis]);
            let length = away[0].abs().max(away[1].abs()).max(1.0);
            (0..STEPS).find_map(|number| {
                let share = (f64::from(number) / length).min(1.0);
                let cell = [0, 1].map(|axis| (away[axis] * (share - 1.0)).round());
                let place = [0, 1].map(|axis| middle[axis] + cell[axis] * step[axis]);
                let side = |axis: usize, count: u32| {
                    // Отрицательный шаг кладёт сетку с другого края.
                    let along = cell[axis] * spacing[axis].signum() + f64::from(count - 1) / 2.0;
                    (0.0..f64::from(count))
                        .contains(&along)
                        .then_some(along as u32)
                };
                let (column, row) = (side(0, columns)?, side(1, rows)?);
                self.contains(place).then_some(row * columns + column)
            })
        };
        (0..DIRECTIONS)
            .filter_map(farthest)
            .filter_map(cell_inside)
            .collect()
    }

    /// Внутри ли фигуры эта точка: сколько раз её край обходит точку кругом.
    pub(super) fn contains(&self, [x, y]: [f64; 2]) -> bool {
        let turns = self.segments.iter().map(|segment| {
            let [x0, y0, x1, y1] = segment.map(f64::from);
            if (y0 <= y) == (y1 <= y) || x0 + (y - y0) / (y1 - y0) * (x1 - x0) <= x {
                return 0;
            }
            if y1 > y0 { 1 } else { -1 }
        });
        turns.sum::<i32>() != 0
    }
}

/// Сетка внутри фигуры: столбцы, строки и её середина. Она закрывает фигуру целиком.
pub fn cells_inside(guide: &Guide, spacing: [f64; 2]) -> ([u32; 2], [f64; 2]) {
    let [left, top, right, bottom] = guide.bounds();
    let count = |length: f64, step: f64| {
        // Нечётное число: одна копия всегда стоит посередине.
        let half = (length / 2.0 / step.abs().max(LEAST_SPACING)).floor();
        half.min(f64::from(MOST_COPIES)) as u32 * 2 + 1
    };
    let cells = [
        count(right - left, spacing[0]),
        count(bottom - top, spacing[1]),
    ];
    (cells, [(left + right) / 2.0, (top + bottom) / 2.0])
}

/// Теснее копии внутри фигуры не стоят: с нулевым шагом их было бы бесконечно много.
const LEAST_SPACING: f64 = 0.5;
