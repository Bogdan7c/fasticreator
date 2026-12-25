//! Фигуры сценария: ручки называются так же, как в файле проекта.
use super::{
    steps::PenPoint,
    values::{PLACING, Refusal, Taking, color, knob_value, unknown},
};
use crate::model::{
    mask::{ContourPoint, MaskVector},
    settings::FrameSize,
    shape::{PenPath, Shape, ShapeBuild, ShapeEdit, ShapeKind},
};
use effect_catalog::KnobValues;
use property::{Id, Knob};
use serde_json::{Value, json};

/// Короткие слова на месте двух-трёх ручек.
pub(super) const SHORT: [&str; 4] = ["size", "line", "dashes", "round"];
/// Ручки, которые в сценарии зовутся иначе, чем в файле проекта: `kind` подписан в окне, а `start` у любого
/// клипа — его время.
const RENAMED: [(&str, &str); 2] = [("kind", "form"), ("arc_start", "start")];

pub(super) fn kind_named(name: &str) -> Result<ShapeKind, Refusal> {
    ShapeKind::from_key(name).ok_or_else(|| format!("there is no shape \"{name}\""))
}

/// Фигура и место её середины, если его задали сами точки: у линии и пера они уже в кадре.
pub(super) fn dressed(
    shape: Shape,
    options: Taking,
) -> Result<(Shape, Option<MaskVector>), Refusal> {
    let kind = shape.kind();
    let mut shape = shape;
    shape.edit(ShapeEdit::Values(values(&shape, options)?));
    if kind.build() == ShapeBuild::Box {
        return Ok((shape, None));
    }
    let (shape, middle) = shape.centered();
    Ok((shape, Some(middle)))
}

/// Значения ручек фигуры по словам сценария.
pub(super) fn values(shape: &Shape, options: Taking) -> Result<KnobValues, Refusal> {
    let kinds = shape.kinds();
    let values = spelled_out(shape.kind(), options)?
        .into_iter()
        .map(|(name, value)| {
            let knob = knob_of(&kinds, &name)?;
            Ok((knob.id(), knob_value(knob, &value)?))
        });
    values.collect()
}

pub(super) fn penned(points: &[PenPoint], frame: FrameSize) -> Result<Shape, Refusal> {
    let vector = |[x, y]: [f32; 2]| MaskVector::new(x, y);
    let points = points.iter().map(|point| {
        let (at, before, after) = match *point {
            PenPoint::Corner(at) => (at, [0.0; 2], [0.0; 2]),
            PenPoint::Bent { at, before, after } => (at, before, after),
        };
        ContourPoint {
            position: vector(at),
            handle_in: vector(before),
            handle_out: vector(after),
        }
    });
    let path = PenPath::new(points.collect());
    let path = path.ok_or("a pen path needs from 2 to 2000 points")?;
    let is_closed = false;
    Ok(Shape::penned(path, is_closed, frame))
}

/// Ручка по имени. `kinds` — все виды, которыми фигура бывает: у круга, который станет звездой, есть и лучи.
pub(super) fn knob_of(kinds: &[ShapeKind], name: &str) -> Result<&'static Knob, Refusal> {
    let real = RENAMED.iter().find(|(script, _)| *script == name);
    let id = Id::new(real.map_or(name, |(_, file)| file));
    let knob = id.and_then(|id| kinds.iter().find_map(|kind| kind.knob(id)));
    knob.ok_or_else(|| {
        let known = kinds.iter().flat_map(|kind| kind.knobs()).map(name_of);
        let known = PLACING.into_iter().chain(SHORT).chain(known);
        unknown(name, known)
    })
}

/// Как ручку зовут в сценарии.
pub(super) fn name_of(knob: &Knob) -> &'static str {
    let id = knob.id().as_str();
    let renamed = RENAMED.iter().find(|(_, file)| *file == id);
    renamed.map_or(id, |(script, _)| script)
}

/// Краска в ключах: `fill` со значением-цветом — это цвет заливки, а не её вид.
pub(super) fn painted<'a>(name: &'a str, value: &Value) -> &'a str {
    let is_list = value.is_array();
    match name {
        "fill" if is_list => "fill_gradient",
        "fill" if color(value).is_some() => "fill_color",
        "line" if is_list => "line_gradient",
        "line" => "outline_color",
        _ => name,
    }
}

/// Короткие слова превращаются в настоящие ручки.
fn spelled_out(kind: ShapeKind, mut options: Taking) -> Result<Vec<(String, Value)>, Refusal> {
    let mut spelled: Vec<(String, Value)> = Vec::new();
    let mut add = |name: &str, value: Value| spelled.push((name.to_owned(), value));
    if let Some([width, height]) = options.point("size")? {
        add("width", json!(width));
        add("height", json!(height));
    }
    let has_outline_switch = kind.build() != ShapeBuild::Line
        && Id::new("outline").is_some_and(|id| kind.knob(id).is_some());
    let mut paint = |options: &mut Taking, name: &str, ink: [&str; 3]| -> Option<()> {
        let value = options.take(name)?;
        let [choice, plain, blend] = ink;
        // Список цветов — градиент, один цвет — ровная краска, остальное — имя варианта.
        let (kind, knob) = match &value {
            Value::Array(_) => ("gradient", blend),
            _ if color(&value).is_some() => ("color", plain),
            _ => {
                add(choice, value);
                return None;
            }
        };
        add(choice, json!(kind));
        add(knob, value);
        Some(())
    };
    paint(
        &mut options,
        "fill",
        ["fill", "fill_color", "fill_gradient"],
    );
    let line = ["line_ink", "outline_color", "line_gradient"];
    let is_lined = paint(&mut options, "line", line).is_some();
    if is_lined && has_outline_switch {
        add("outline", json!(true));
    }
    if let Some([dash, gap]) = options.point("dashes")? {
        add("dashed", json!(true));
        add("dash", json!(dash));
        add("dash_gap", json!(gap));
    }
    if options.read("round", "true or false", Value::as_bool)? == Some(true) {
        add("line_cap", json!("round"));
        add("outline_corners", json!("round"));
    }
    spelled.extend(options.rest());
    Ok(spelled)
}
