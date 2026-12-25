//! Кривая, градиент и сетка из описания.
use super::{
    error::Problem,
    fields::{AxisField, KnobFields},
    knobs::{colour_kind, expected, hex_color, required, single, span},
};
use crate::{
    Curve, CurveAxis, CurveKnob, Form, FormPoint, Gradient, GradientKnob, GradientStop, Grid,
    GridKnob, Opacity, Span,
};
use toml::Value;

/// Обычная кривая: и вход, и выход от нуля до единицы.
const UNIT: Span = Span {
    least: 0.0,
    most: 1.0,
};
/// Узел сетки можно увести на всю сторону картинки.
const SHIFTS: Span = Span {
    least: -1.0,
    most: 1.0,
};

/// Без `default` — прямая из угла в угол: такая кривая ничего не меняет.
pub(super) fn curve(fields: &mut KnobFields) -> Result<CurveKnob, Problem> {
    const HINT: &str = "2 to 32 points `[x, y]`, `x` growing from 0 to 1";
    let axis = fields.axis.take().map_or(CurveAxis::Plain, axis);
    let limits = limits(fields, UNIT)?;
    let default = match fields.default.take() {
        Some(value) => points(&value, axis),
        None => Curve::straight(limits.least, limits.most),
    };
    let default = default
        .filter(|curve| curve.ends() == axis.ends())
        .ok_or(expected("default", HINT))?;
    if !default.points().iter().all(|[_, y]| limits.contains(*y)) {
        return Err(Problem::DefaultOutsideLimits);
    }
    let color = fields.color.take().map(|color| {
        let solid = hex_color(&color).filter(|color| color[3] == 1.0);
        solid.ok_or(expected("color", "a color like \"#ff8800\""))
    });
    Ok(CurveKnob {
        default,
        limits,
        axis,
        graph: fields.graph.take(),
        color: color.transpose()?,
    })
}

const fn axis(field: AxisField) -> CurveAxis {
    match field {
        AxisField::Tone => CurveAxis::Tone,
        AxisField::Hue => CurveAxis::Hue,
        AxisField::Saturation => CurveAxis::Saturation,
    }
}

pub(super) fn gradient(fields: &mut KnobFields) -> Result<GradientKnob, Problem> {
    const HINT: &str = "2 to 16 stops like `{ at = 0.5, color = \"#ff8800\" }`, `at` growing \
                        from 0 to 1; see-through colors need `opacity = true`";
    let (opacity, space) = colour_kind(fields)?;
    let is_allowed = |stop: &GradientStop| opacity == Opacity::Adjustable || stop.color[3] == 1.0;
    let default = stops(&required(&mut fields.default, "default")?)
        .filter(|gradient| gradient.stops().iter().all(is_allowed))
        .ok_or(expected("default", HINT))?;
    Ok(GradientKnob {
        default,
        opacity,
        space,
    })
}

/// Заводская сетка всегда ровная, поэтому `default` ей не нужен.
pub(super) fn grid(fields: &mut KnobFields) -> Result<GridKnob, Problem> {
    let size = required(&mut fields.size, "size")?;
    let at_rest = Grid::at_rest(size).ok_or(expected("size", "two whole numbers from 2 to 12"))?;
    let limits = limits(fields, SHIFTS)?;
    if !limits.contains(0.0) {
        return Err(expected("limits", "a range that includes 0"));
    }
    Ok(GridKnob { at_rest, limits })
}

fn limits(fields: &mut KnobFields, usual: Span) -> Result<Span, Problem> {
    let limits = fields.limits.take().map(|limits| span(limits, "limits"));
    Ok(limits.transpose()?.unwrap_or(usual))
}

/// Пары чисел в квадратных скобках.
fn pairs(value: &Value) -> Option<Vec<[f32; 2]>> {
    let pairs = value.as_array()?.iter().map(|pair| {
        let numbers: Option<Vec<f32>> = pair.as_array()?.iter().map(single).collect();
        numbers?.try_into().ok()
    });
    pairs.collect()
}

pub(super) fn points(value: &Value, axis: CurveAxis) -> Option<Curve> {
    Curve::with_ends(pairs(value)?, axis.ends())
}

pub(super) fn stops(value: &Value) -> Option<Gradient> {
    let stops = value.as_array()?.iter().map(|stop| {
        let fields = stop.as_table()?;
        Some(GradientStop {
            at: single(fields.get("at")?)?,
            color: hex_color(fields.get("color")?.as_str()?)?,
        })
    });
    Gradient::new(stops.collect::<Option<_>>()?)
}

/// Сдвиги всех узлов подряд, строка за строкой.
pub(super) fn shifts(value: &Value, size: [usize; 2]) -> Option<Grid> {
    Grid::new(size, pairs(value)?)
}

/// Путь: точки `[x, y, reach_x, reach_y]`, усы которых смотрят в обе стороны одинаково.
pub(super) fn path(fields: &mut KnobFields) -> Result<Form, Problem> {
    let default = required(&mut fields.default, "default")?;
    let hint = expected("default", "2 or more points `[x, y, reach_x, reach_y]`");
    knots(&default).ok_or(hint)
}

pub(super) fn knots(value: &Value) -> Option<Form> {
    let points = value.as_array()?.iter().map(|point| {
        let numbers: Option<Vec<f32>> = point.as_array()?.iter().map(single).collect();
        let [x, y, across, down] = numbers?.try_into().ok()?;
        Some(FormPoint {
            at: [x, y],
            before: [-across, -down],
            after: [across, down],
        })
    });
    let points: Vec<FormPoint> = points.collect::<Option<_>>()?;
    (points.len() > 1).then(|| Form::Drawn(points.into()))
}
