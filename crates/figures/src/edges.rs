//! Края для видеокарты: отрезки в пикселях картинки.
use crate::{Figure, Line, Outlines, Rule, Side, Step};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::{simplify::SimplifyShape, single::SingleFloatOverlay},
};
use kurbo::{Affine, BezPath, PathEl};

/// Отрезок края: `[x0, y0, x1, y1]`.
pub type Segment = [f32; 4];
/// Замкнутые ломаные.
type Rings = Vec<Vec<[f64; 2]>>;

/// На сколько пикселей ломаная может отойти от настоящей кривой.
const FLATNESS: f64 = 0.08;

/// Куда ложится фигура на картинке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvas {
    /// Середина фигуры в пикселях картинки.
    pub center: [f64; 2],
    /// Пикселей картинки в единице фигуры.
    pub scale: f64,
}

/// Область, заданная своими краями.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edges(pub Vec<Segment>);

/// Фигура, готовая к рисованию.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Traced {
    pub fill: Edges,
    pub line: Edges,
}

impl Traced {
    /// Прямоугольник, в котором лежит всё видимое. `None` — рисовать нечего.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        let all = self.fill.0.iter().chain(&self.line.0);
        all.copied().reduce(|known, [x0, y0, x1, y1]| {
            let [left, top, right, bottom] = known;
            [
                left.min(x0).min(x1),
                top.min(y0).min(y1),
                right.max(x0).max(x1),
                bottom.max(y0).max(y1),
            ]
        })
    }
}

/// Замкнутые кольца этих отрезков: берега и дырки.
pub fn rings_of(edges: &Edges) -> Vec<Vec<[f32; 2]>> {
    let mut rings: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut last = None;
    for [x0, y0, x1, y1] in edges.0.iter().copied() {
        match rings.last_mut() {
            Some(ring) if last == Some([x0, y0]) && ring[0] != [x0, y0] => ring.push([x0, y0]),
            _ => rings.push(vec![[x0, y0]]),
        }
        last = Some([x1, y1]);
    }
    rings.retain(|ring| ring.len() > 2);
    rings
}

/// Общий край заливки и обводки: там, где они налезают друг на друга, внутренних краёв не остаётся.
pub fn silhouette(fill: &Edges, line: &Edges) -> Vec<Vec<[f32; 2]>> {
    let (fill, line) = (rings_of(fill), rings_of(line));
    let shapes = fill.overlay(&line, OverlayRule::Union, FillRule::NonZero);
    shapes.into_iter().flatten().collect()
}

/// Края фигуры размером `size` и её обводки.
pub fn trace(figure: &Figure, size: [f64; 2], line: Option<&Line>, canvas: Canvas) -> Traced {
    if canvas.scale <= 0.0 {
        return Traced::default();
    }
    let tolerance = FLATNESS / canvas.scale;
    let path = figure.path(size);
    // Числа приходят и от пружин, и из чужих файлов. Из не-числа фигуры не выйдет.
    if path.is_empty() || !path.is_finite() {
        return Traced::default();
    }
    let body = inside(figure, &path, size, tolerance);
    let line = line.filter(|line| line.is_visible()).map(|line| {
        let around = rings(&line.around(&path, tolerance), tolerance);
        let kept = match line.side {
            Side::Middle => around.simplify_shape(FillRule::NonZero),
            Side::Inside => around.overlay(&body, OverlayRule::Intersect, FillRule::NonZero),
            Side::Outside => around.overlay(&body, OverlayRule::Difference, FillRule::NonZero),
        };
        edges(kept, canvas)
    });
    Traced {
        fill: if figure.is_open() {
            Edges::default()
        } else {
            edges(body.simplify_shape(FillRule::NonZero), canvas)
        },
        line: line.unwrap_or_default(),
    }
}

/// Внутренность фигуры кусками: в каждом сначала берег, потом дырки.
pub(crate) fn body(figure: &Figure, size: [f64; 2], tolerance: f64) -> Vec<Rings> {
    let path = figure.path(size);
    if !path.is_finite() {
        return Vec::new();
    }
    inside(figure, &path, size, tolerance).simplify_shape(FillRule::NonZero)
}

fn inside(figure: &Figure, path: &BezPath, size: [f64; 2], tolerance: f64) -> Rings {
    match figure {
        Figure::Outlines(outlines) => pieces(outlines, size, tolerance),
        _ => rings(path, tolerance),
    }
}

/// Кольца без самопересечений. Дырка, которую вынесло за берег, — это пустота, а не лишнее пятно.
pub(crate) fn settled(shapes: &Rings) -> Rings {
    shapes
        .simplify_shape(FillRule::Positive)
        .into_iter()
        .flatten()
        .collect()
}

/// Куски линии `line` вокруг фигуры с их местом на ней, в пикселях картинки: по ним красят градиентом
/// вдоль.
pub fn steps(figure: &Figure, size: [f64; 2], line: &Line, canvas: Canvas) -> Vec<Step> {
    let path = figure.path(size);
    let is_sound = canvas.scale > 0.0 && line.is_visible();
    if !is_sound || path.is_empty() || !path.is_finite() {
        return Vec::new();
    }
    let onto =
        |place: [f64; 2]| [0, 1].map(|axis| canvas.center[axis] + place[axis] * canvas.scale);
    let steps = line.steps(&path, FLATNESS / canvas.scale).into_iter();
    steps
        .map(|step| Step {
            from: onto(step.from),
            to: onto(step.to),
            half_width: step.half_width * canvas.scale,
            ..step
        })
        .collect()
}

/// Общая область двух контуров.
pub(crate) fn joined(one: &BezPath, another: &BezPath) -> Rings {
    // Единица фигуры — пиксель проекта, и точности с запасом хватает на увеличение.
    const CLOSE: f64 = FLATNESS / 8.0;
    let (one, another) = (rings(one, CLOSE), rings(another, CLOSE));
    let whole = one.overlay(&another, OverlayRule::Union, FillRule::NonZero);
    whole.into_iter().flatten().collect()
}

pub(crate) fn path_of(rings: &Rings) -> BezPath {
    let mut path = BezPath::new();
    for ring in rings {
        for (index, point) in ring.iter().enumerate() {
            let point = (point[0], point[1]);
            if index == 0 {
                path.move_to(point);
            } else {
                path.line_to(point);
            }
        }
        path.close_path();
    }
    path
}

/// Внутренность готовых контуров: у каждого куска правило дырок своё, а вместе куски складываются.
fn pieces(outlines: &Outlines, size: [f64; 2], tolerance: f64) -> Rings {
    let bodies = outlines.paths(size).flat_map(|(path, rule)| {
        let rule = match rule {
            Rule::Winding => FillRule::NonZero,
            Rule::EvenOdd => FillRule::EvenOdd,
        };
        rings(&path, tolerance).simplify_shape(rule)
    });
    bodies.flatten().collect()
}

fn rings(path: &BezPath, tolerance: f64) -> Rings {
    let mut rings = Rings::new();
    kurbo::flatten(path, tolerance, |element| match element {
        PathEl::MoveTo(point) => rings.push(vec![[point.x, point.y]]),
        PathEl::LineTo(point) => {
            if let Some(ring) = rings.last_mut() {
                ring.push([point.x, point.y]);
            }
        }
        // Ломаная уже без кривых, а замыкает её тот, кто читает.
        PathEl::QuadTo(..) | PathEl::CurveTo(..) | PathEl::ClosePath => {}
    });
    rings.retain(|ring| ring.len() >= 3);
    rings
}

fn edges(shapes: Vec<Rings>, canvas: Canvas) -> Edges {
    let place =
        Affine::translate((canvas.center[0], canvas.center[1])) * Affine::scale(canvas.scale);
    let onto = |[x, y]: [f64; 2]| {
        let point = place * kurbo::Point::new(x, y);
        [point.x as f32, point.y as f32]
    };
    let mut segments = Vec::new();
    for ring in shapes.into_iter().flatten() {
        for (index, from) in ring.iter().enumerate() {
            let [x0, y0] = onto(*from);
            let [x1, y1] = onto(ring[(index + 1) % ring.len()]);
            segments.push([x0, y0, x1, y1]);
        }
    }
    Edges(segments)
}

#[cfg(test)]
#[path = "edges_tests.rs"]
mod tests;
