//! Линия вдоль контура: обводка фигуры, прямая, стрелка или путь пера.
use crate::{
    run::{Run, runs},
    tip::{Tip, facing},
};
use kurbo::{
    Affine, BezPath, Cap as End, Circle, Join as Corner, Point, Shape as _, Stroke, StrokeOpts,
    stroke,
};

/// По какую сторону от края идёт обводка.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    Inside,
    #[default]
    Middle,
    Outside,
}

/// Чем обводка поворачивает на углу.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Join {
    #[default]
    Sharp,
    Round,
    Cut,
}

/// Чем обрываются линия и каждый штрих пунктира.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cap {
    #[default]
    Flat,
    Round,
    /// Прямой, но на половину толщины длиннее.
    Square,
}

/// Пунктир: длина штриха, промежутка и сдвиг вдоль линии.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dashes {
    pub dash: f64,
    pub gap: f64,
    pub shift: f64,
}

/// Острый луч звезды дал бы обводке иглу во весь кадр: длиннее стольких толщин угол срезается.
const LONGEST_SPIKE: f64 = 8.0;
/// Больше штрихов глаз уже не различит, а видеокарта считала бы каждый.
const MOST_DASHES: f64 = 2000.0;
/// Короче этой доли линии от неё ничего не видно: на нуле прорисовки пусто, без точки.
const SHORTEST: f64 = 1e-6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub width: f64,
    pub side: Side,
    pub join: Join,
    /// Во сколько раз фигуру потом растянут по каждой стороне. Обводка от этого не толстеет: она
    /// считается уже на растянутой фигуре.
    pub stretch: [f64; 2],
    pub cap: Cap,
    pub dashes: Option<Dashes>,
    /// На какой доле видимой длины линия сужается в ноль у начала и у конца.
    pub taper: [f64; 2],
    /// Какая часть линии нарисована: доли её длины.
    pub drawn: [f64; 2],
    /// Чем кончается незамкнутая линия: начало и конец.
    pub tips: [Tip; 2],
    /// Во сколько раз концы больше обычных.
    pub tip_size: f64,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            width: 1.0,
            side: Side::default(),
            join: Join::default(),
            stretch: [1.0; 2],
            cap: Cap::default(),
            dashes: None,
            taper: [0.0; 2],
            drawn: Self::WHOLE,
            tips: [Tip::None; 2],
            tip_size: 1.0,
        }
    }
}

/// Кусок пути, вдоль которого меняется цвет.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub from: [f64; 2],
    pub to: [f64; 2],
    /// Доля всей линии в начале и в конце куска.
    pub shares: [f64; 2],
    /// Насколько далеко в сторону от пути ещё красит этот кусок.
    pub half_width: f64,
}

impl Line {
    pub const WHOLE: [f64; 2] = [0.0, 1.0];

    /// Область линии вокруг контура, пока без отрезанной стороны.
    pub(crate) fn around(&self, path: &BezPath, tolerance: f64) -> BezPath {
        let (stretch, tolerance) = self.stretched(tolerance);
        let path = stretch * path;
        let outline = if self.is_plain() {
            stroke(path, &self.style(), &StrokeOpts::default(), tolerance)
        } else {
            let mut outline = BezPath::new();
            for run in runs(&path, tolerance) {
                self.add_run(&run, tolerance, &mut outline);
            }
            outline
        };
        stretch.inverse() * outline
    }

    /// Куски пути с их местом на линии: по ним красят градиентом вдоль.
    pub(crate) fn steps(&self, path: &BezPath, tolerance: f64) -> Vec<Step> {
        let (stretch, tolerance) = self.stretched(tolerance);
        let back = stretch.inverse();
        let narrow = self.stretch[0].min(self.stretch[1]);
        let widest = self.tips.map(Tip::half_width);
        let head = widest[0].max(widest[1]).max(0.5) * self.tip_size.max(1.0);
        // Запас закрывает острые углы и концы: лишнее всё равно обрежет сама линия.
        let half_width = self.painted_width() * (head + 0.5) / narrow;
        let mut steps = Vec::new();
        for run in runs(&(stretch * path), tolerance) {
            let whole = run.length();
            let marked: Vec<_> = run.marked().collect();
            steps.extend(marked.windows(2).map(|pair| {
                let [(from, start), (to, end)] = [pair[0], pair[1]];
                let plain = |point: Point| {
                    let point = back * point;
                    [point.x, point.y]
                };
                Step {
                    from: plain(from),
                    to: plain(to),
                    shares: [start / whole, end / whole],
                    half_width,
                }
            }));
        }
        steps
    }

    fn stretched(&self, tolerance: f64) -> (Affine, f64) {
        let [across, down] = self.stretch;
        let stretch = Affine::scale_non_uniform(across, down);
        (stretch, tolerance * across.min(down))
    }

    /// Половина обводки ляжет не с той стороны края и пропадёт, поэтому она вдвое шире.
    fn painted_width(&self) -> f64 {
        match self.side {
            Side::Middle => self.width,
            Side::Inside | Side::Outside => self.width * 2.0,
        }
    }

    /// Обычная обводка: её можно вести по самим кривым.
    fn is_plain(&self) -> bool {
        self.dashes.is_none_or(|dashes| dashes.gap <= 0.0)
            && self.taper == [0.0; 2]
            && self.drawn == Self::WHOLE
            && self.tips == [Tip::None; 2]
    }

    fn style(&self) -> Stroke {
        Stroke::new(self.painted_width())
            .with_caps(match self.cap {
                Cap::Flat => End::Butt,
                Cap::Round => End::Round,
                Cap::Square => End::Square,
            })
            .with_miter_limit(LONGEST_SPIKE)
            .with_join(match self.join {
                Join::Sharp => Corner::Miter,
                Join::Round => Corner::Round,
                Join::Cut => Corner::Bevel,
            })
    }

    fn add_run(&self, run: &Run, tolerance: f64, outline: &mut BezPath) {
        let whole = run.length();
        let [from, to] = self.drawn.map(|share| share.clamp(0.0, 1.0) * whole);
        let seen = to - from;
        if seen <= whole * SHORTEST {
            return;
        }
        let is_whole_ring = run.is_closed && seen >= whole * (1.0 - SHORTEST);
        let tips = if run.is_closed {
            [Tip::None; 2]
        } else {
            self.tips
        };
        let width = self.painted_width();
        // Пока линия короче своих концов, они растут вместе с ней.
        let lengths = tips.map(|tip| tip.length() * width * self.tip_size);
        let grown = (seen / (lengths[0] + lengths[1])).min(1.0) * self.tip_size;
        let insets = tips.map(|tip| tip.inset() * width * grown);
        let body = [from + insets[0], to - insets[1]];
        if body[1] > body[0] {
            for piece in self.pieces(run, body, is_whole_ring) {
                self.add_piece(&piece, [from, to], tolerance, outline);
            }
        }
        for (tip, nose, is_last) in [(tips[0], from, false), (tips[1], to, true)] {
            if tip == Tip::None {
                continue;
            }
            let length = tip.length() * width * grown;
            let toward = facing(run, nose, length, is_last);
            let head = tip.outline(run.at(nose), toward, width * grown, tolerance);
            outline.extend(head);
        }
    }

    /// Что от линии остаётся после пунктира.
    fn pieces(&self, run: &Run, [from, to]: [f64; 2], is_whole_ring: bool) -> Vec<Run> {
        let dashes = self
            .dashes
            .filter(|dashes| dashes.gap > 0.0 && dashes.dash >= 0.0 && dashes.shift.is_finite());
        let Some(Dashes { dash, gap, shift }) = dashes else {
            let whole = is_whole_ring.then(|| run.clone());
            return vec![whole.unwrap_or_else(|| run.cut(from, to))];
        };
        let least = run.length() / MOST_DASHES;
        let period = (dash + gap).max(least);
        // Нулевой штрих с круглыми концами — это точки.
        let dash = dash.max(period * SHORTEST);
        // Счёт идёт от начала всей линии: пока она рисуется, штрихи стоят на месте.
        let first = ((from - shift - dash) / period).floor();
        let starts = (0..).map(|index| shift + (first + f64::from(index)) * period);
        starts
            .take_while(|start| *start < to)
            .map(|start| [start.max(from), (start + dash).min(to)])
            .filter(|[start, end]| end > start)
            .map(|[start, end]| run.cut(start, end))
            .collect()
    }

    fn add_piece(&self, piece: &Run, seen: [f64; 2], tolerance: f64, outline: &mut BezPath) {
        if self.taper == [0.0; 2] {
            let line = stroke(
                piece.path(),
                &self.style(),
                &StrokeOpts::default(),
                tolerance,
            );
            outline.extend(line);
            return;
        }
        let [start, end] = seen;
        let taper = self
            .taper
            .map(|share| share.clamp(0.0, 1.0) * (end - start));
        let half = |mark: f64| {
            let part = |away: f64, over: f64| if over > 0.0 { away / over } else { 1.0 };
            let narrow = part(mark - start, taper[0]).min(part(end - mark, taper[1]));
            self.painted_width() / 2.0 * narrow.clamp(0.0, 1.0)
        };
        // Сужение начинается и кончается ровно в своём месте, даже на прямой из двух точек.
        let piece = piece.split_at(&[start + taper[0], end - taper[1]]);
        let sides: Vec<_> = piece
            .marked()
            .enumerate()
            .map(|(index, (point, mark))| {
                let across = piece.normal(index) * half(mark);
                [point + across, point - across]
            })
            .collect();
        for pair in sides.windows(2) {
            let [[left, right], [next_left, next_right]] = [pair[0], pair[1]];
            outline.extend(turned([left, next_left, next_right, right]));
        }
        let last = piece.points().len().saturating_sub(1);
        for (index, (point, mark)) in piece.marked().enumerate() {
            let is_end = (index == 0 || index == last) && self.cap == Cap::Round;
            if is_end || piece.turns_sharply(index) {
                outline.extend(Circle::new(point, half(mark)).to_path(tolerance));
            }
        }
    }

    /// Есть ли что рисовать. Сложенную в линию фигуру обвести нельзя.
    pub(crate) fn is_visible(&self) -> bool {
        let numbers = [self.width, self.stretch[0], self.stretch[1], self.tip_size];
        let is_sound = [self.taper, self.drawn];
        numbers
            .iter()
            .all(|number| *number > 0.0 && number.is_finite())
            && is_sound.iter().flatten().all(|share| share.is_finite())
    }
}

/// Четырёхугольник ленты, обойдённый всегда в одну сторону: соседние складываются, а не вычитаются.
fn turned(points: [Point; 4]) -> BezPath {
    let mut path = BezPath::new();
    path.move_to(points[0]);
    for point in &points[1..] {
        path.line_to(*point);
    }
    path.close_path();
    if path.area() < 0.0 {
        path = path.reverse_subpaths();
    }
    path
}

/// Насколько линия выходит за край фигуры, если углы не острее, чем бывают у луча.
pub fn reach(line: &Line) -> f64 {
    let beyond = match line.side {
        Side::Inside => 0.0,
        Side::Middle => line.width / 2.0,
        Side::Outside => line.width,
    };
    let corner = match (line.join, line.cap) {
        (Join::Sharp, _) => LONGEST_SPIKE,
        (_, Cap::Square) => std::f64::consts::SQRT_2,
        _ => 1.0,
    };
    let tips = line.tips.map(Tip::half_width);
    let head = tips[0].max(tips[1]) * line.width * line.tip_size;
    (beyond.max(0.0) * corner).max(head)
}
