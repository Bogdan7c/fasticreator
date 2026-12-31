//! Что стоит в строении на месте работы человека. Строение обязано открываться, поэтому нарисованное, снятое и сыгранное не пропадает, а
//! заменяется условным: точек, нот и строк столько же, а какими они были, не узнать.
use serde_json::{Value, json};

/// Радиус круга, по которому расходятся точки. Рисунку и маске подходит любой: важно лишь, что он не ноль.
const RADIUS: f64 = 0.25;
/// Углы ровной поверхности: по часовой стрелке от левого верхнего.
const SQUARE: [f64; 8] = [-0.5, -0.5, 0.5, -0.5, 0.5, 0.5, -0.5, 0.5];
/// Ми первой октавы и любая другая нота — теперь до.
const SAME_NOTE: f64 = 60.0;

/// Делает из прежнего значения условное.
type StandIn = fn(Value) -> Value;

/// Поля, у которых в строении не прежнее значение, а условное: запись, поле и чем его заменяют.
const REPLACED: &[(&str, &str, StandIn)] = &[
    ("TrackFile", "knots", in_a_circle),
    ("MaskFile", "contour", in_a_circle),
    ("MaskFile", "poses", each_in_a_circle),
    ("MaskObjectFile", "points", in_a_circle),
    ("MaskObjectFile", "extra", in_a_circle),
    ("MaskObjectFile", "frame", |_| json!([0.25, 0.25, 0.5, 0.5])),
    // Форма у ручки бывает и названной словом: её не рисовали.
    ("KnobValueFile", "form", in_a_circle),
    ("FormFile", "from", in_a_circle),
    ("FormFile", "to", in_a_circle),
    // Отпечаток файла узнаёт рисунок не хуже имени.
    ("DrawingFileFile", "print", |_| json!(0)),
    // Снятое с материала: как ехал в кадре предмет.
    ("TrackedObjectFile", "outline", |_| {
        json!([0.5, 0.5, 0.25, 0.25, 0.0])
    }),
    ("TrackedObjectFile", "path", at_rest),
    ("FitKeyFile", "corners", |_| json!(SQUARE)),
    ("FollowFile", "home", |_| json!([0.0, 0.0, 1.0, 0.0])),
    ("FollowFile", "home_corners", |_| json!(SQUARE)),
    // Мелодия.
    ("NoteFile", "pitch", |_| json!(SAME_NOTE)),
    ("PlaysFile", "pitch", |_| json!(SAME_NOTE)),
    // Числа, которые человек показывает зрителю.
    ("ChartRowFile", "value", |_| json!(1.0)),
    ("TextDesignFile", "counts_from", |_| json!(0.0)),
];

/// Путь предмета записан строкой: условным его делает [`at_rest`], и ему нужна сама строка, а не буквы на её месте.
pub(super) fn reads_the_text(record: &str, field: &str) -> bool {
    (record, field) == ("TrackedObjectFile", "path")
}

/// Значение поля, каким оно будет в строении.
pub(super) fn replaced(record: &str, field: &str, value: Value) -> Value {
    let mut known = REPLACED.iter();
    let own = known.find(|(known, name, _)| *known == record && *name == field);
    match own {
        Some((_, _, replace)) if !value.is_null() => replace(value),
        _ => value,
    }
}

/// Столько же точек, но по кругу. Точка записана двумя числами, тройкой пар или шестью числами подряд: место и два уса.
fn in_a_circle(value: Value) -> Value {
    let Value::Array(points) = value else {
        return value;
    };
    let count = points.len().max(1) as f64;
    let places = (0..points.len()).map(|index| {
        let (sine, cosine) = (std::f64::consts::TAU * index as f64 / count).sin_cos();
        [RADIUS * cosine, RADIUS * sine]
    });
    let placed = points.iter().zip(places).map(|(point, [x, y])| {
        let parts = point.as_array().map_or(0, Vec::len);
        match parts {
            3 => json!([[x, y], [0.0, 0.0], [0.0, 0.0]]),
            6 => json!([x, y, 0.0, 0.0, 0.0, 0.0]),
            _ => json!([x, y]),
        }
    });
    placed.collect()
}

fn each_in_a_circle(value: Value) -> Value {
    match value {
        Value::Array(outlines) => outlines.into_iter().map(in_a_circle).collect(),
        other => other,
    }
}

/// Путь предмета: кадры и доверие к ним прежние, а сам предмет стоит. Непонятная запись не остаётся никакой.
fn at_rest(value: Value) -> Value {
    let path = value.as_str().unwrap_or_default();
    let frames = path.split(';').map(|frame| {
        let parts: Vec<&str> = frame.split(' ').collect();
        let [ticks, _, _, _, _, trust, .., tilt] = parts[..] else {
            return String::new();
        };
        let is_plain = ticks.parse::<i64>().is_ok() && trust.len() == 1 && tilt.len() == 1;
        if !is_plain {
            return String::new();
        }
        let corners = SQUARE.map(|number| number.to_string()).join(" ");
        format!("{ticks} 0 0 1 0 {trust} {corners} {tilt}")
    });
    frames.collect::<Vec<_>>().join(";").into()
}
