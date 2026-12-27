//! Фигуры: вид, ручки, контуры рисунка и клипы, которых фигура касается.
use super::{
    Around, Wire,
    amounts::{ClipPoints, FramePoint},
    field,
    ids::ClipRef,
    is_default,
    knobs::{KnobValues, check_values},
    mirror,
    tracking::Follow,
    tracks::KnobTracks,
};
use crate::{fault::Fault, reasons};
use document::model::{
    drawing::{
        Drawing as ModelDrawing, DrawingFile as ModelFile, DrawnPart as ModelPart,
        Origin as ModelOrigin,
    },
    shape::{Shape as ModelShape, ShapeKind as ModelKind, ShapeKnob},
};
use figures::{Knot, Outlines as ModelOutlines, Piece as ModelPiece, Rule, Track};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mirror! {
    enum ShapeKind = ModelKind {
        Rectangle,
        Ellipse,
        Polygon,
        Star,
        Line,
        /// Та же линия, но с остриём.
        Arrow,
        Callout,
        /// Путь пера: точки ставят рукой.
        Path,
        /// Готовые контуры из файла.
        Drawing,
    }
}

/// Точка контура рисунка. Усы отсчитываются от неё самой.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutlineKnot {
    pub at: [ClipPoints<f64>; 2],
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub before: [ClipPoints<f64>; 2],
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub after: [ClipPoints<f64>; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutlineTrack {
    pub knots: Vec<OutlineKnot>,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub is_closed: bool,
}

/// Контуры, внутренность которых считают вместе: у буквы «о» их два.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutlinePiece {
    pub tracks: Vec<OutlineTrack>,
    /// Дырка через раз, а не по направлению обхода.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub even_odd: bool,
}

/// Контуры рисунка вокруг его середины.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Outlines(pub Vec<OutlinePiece>);

impl Wire for OutlineKnot {
    type Model = Knot;

    fn read(self, around: &Around<'_>) -> Result<Knot, Fault> {
        Ok(Knot {
            at: field!(around, self.at, "at"),
            before: field!(around, self.before, "before"),
            after: field!(around, self.after, "after"),
            // Поднимают перо только буквы, а у рисунка каждый контур — свой список точек.
            lifts: false,
        })
    }

    fn write(model: &Knot) -> Self {
        let Knot {
            at,
            before,
            after,
            lifts: _,
        } = model;
        Self {
            at: Wire::write(at),
            before: Wire::write(before),
            after: Wire::write(after),
        }
    }
}

impl Wire for OutlineTrack {
    type Model = Track;

    fn read(self, around: &Around<'_>) -> Result<Track, Fault> {
        let knots: Vec<Knot> = field!(around, self.knots, "knots");
        Ok(Track {
            knots: knots.into(),
            is_closed: self.is_closed,
        })
    }

    fn write(model: &Track) -> Self {
        Self {
            knots: Wire::write(&model.knots.to_vec()),
            is_closed: model.is_closed,
        }
    }
}

impl Wire for OutlinePiece {
    type Model = ModelPiece;

    fn read(self, around: &Around<'_>) -> Result<ModelPiece, Fault> {
        Ok(ModelPiece {
            tracks: field!(around, self.tracks, "tracks"),
            rule: if self.even_odd {
                Rule::EvenOdd
            } else {
                Rule::Winding
            },
        })
    }

    fn write(model: &ModelPiece) -> Self {
        Self {
            tracks: Wire::write(&model.tracks),
            even_odd: model.rule == Rule::EvenOdd,
        }
    }
}

impl Wire for Outlines {
    type Model = ModelOutlines;

    fn read(self, around: &Around<'_>) -> Result<ModelOutlines, Fault> {
        let outlines = ModelOutlines::restored(self.0.read(around)?);
        outlines.ok_or_else(|| Fault::unreadable("outlines"))
    }

    fn write(model: &ModelOutlines) -> Self {
        Self(Wire::write(&model.pieces().to_vec()))
    }
}

mirror! {
    /// Какой деталь прочитали из файла в последний раз: по этому видно, что в ней тронула рука.
    struct Origin = ModelOrigin {
        #[schemars(extend("x-content" = true))]
        name: String,
        /// Ручки, которым значение дал файл.
        values: KnobValues,
        place: FramePoint,
    }
}

/// Фигура с ручками и их ключами. Неназванные ручки стоят на заводских значениях.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    pub kind: ShapeKind,
    #[serde(default, skip_serializing_if = "KnobValues::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub values: KnobValues,
    #[serde(default, skip_serializing_if = "KnobTracks::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub animation: KnobTracks,
    /// Контуры есть только у рисунка из файла: ему они обязательны, а у фигуры другого вида это отказ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outlines: Option<Outlines>,
    /// Какой деталь пришла из файла. Помнит это сама графика рисунка, новой фигуре её не дают.
    #[serde(skip_serializing_if = "Option::is_none", skip_deserializing)]
    pub origin: Option<Origin>,
    /// Предметы, за которыми едут начало и конец линии: их ставит `tracking.hold_line_end`.
    #[serde(skip_serializing_if = "is_untied", skip_deserializing)]
    pub ties: [Option<Follow>; 2],
    /// Титры, которые фигура облегает; разрезанный титр — всеми своими кусками. Их называет `plate.wrap`.
    #[serde(skip_serializing_if = "Vec::is_empty", skip_deserializing)]
    pub wraps: Vec<Vec<ClipRef>>,
}

fn is_untied(ties: &[Option<Follow>; 2]) -> bool {
    ties.iter().all(Option::is_none)
}

/// Значения ручек фигуры: названные поверх заводских. Размер и подобное у новой фигуры — по кадру, как если бы её
/// взяли из окна.
fn values_for(
    kind: ModelKind,
    values: KnobValues,
    around: &Around<'_>,
) -> Result<effect_catalog::KnobValues, Fault> {
    let own = field!(around, values, "values");
    // Фигура помнит и ручки вида, которым была раньше.
    let described = |id| {
        let others = ModelKind::ALL.into_iter().chain([ModelKind::Drawing]);
        let mut knobs = [kind].into_iter().chain(others);
        knobs.find_map(|kind| kind.knob(id))
    };
    check_values(&own, described)?;
    let usual = ModelShape::fitting(kind, around.project.settings().frame_size());
    let mut values = usual.values().clone();
    values.extend(own);
    Ok(values)
}

impl Wire for Shape {
    type Model = ModelShape;

    fn read(self, around: &Around<'_>) -> Result<ModelShape, Fault> {
        let kind = self.kind.read(around)?;
        let values = values_for(kind, self.values, around)?;
        let animation = field!(around, self.animation, "animation");
        let shape = ModelShape::restored(kind, values, animation);
        match field!(around, self.outlines, "outlines") {
            Some(outlines) if kind == ModelKind::Drawing => Ok(shape.with_outlines(outlines)),
            // Файл хранит контуры только у рисунка: у другой фигуры они молча пропали бы.
            Some(_) => Err(Fault::new(reasons::FIELD_NOT_HERE).inside("outlines")),
            None if kind == ModelKind::Drawing => {
                Err(Fault::new(reasons::FIELD_MISSING).inside("outlines"))
            }
            None => Ok(shape),
        }
    }

    fn write(model: &ModelShape) -> Self {
        Self {
            kind: ShapeKind::write(&model.kind()),
            values: KnobValues::write(model.values()),
            animation: KnobTracks::write(model.keyframes()),
            outlines: model.outlines().map(Outlines::write),
            origin: model.origin().map(Origin::write),
            ties: Wire::write(model.ties()),
            wraps: model
                .wraps()
                .iter()
                .map(|title| title.iter().map(ClipRef::write).collect())
                .collect(),
        }
    }
}

/// Деталь прочитанного рисунка: готовые контуры и то, чем файл их красит.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawnPart {
    /// Имя из файла, единственное в рисунке.
    pub name: String,
    pub outlines: Outlines,
    /// Ручки фигуры вида `drawing`.
    #[serde(default, skip_serializing_if = "KnobValues::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub values: KnobValues,
    /// Место середины от середины кадра.
    pub place: FramePoint,
}

impl Wire for DrawnPart {
    type Model = ModelPart;

    fn read(self, around: &Around<'_>) -> Result<ModelPart, Fault> {
        let shape = ModelShape::traced(field!(around, self.outlines, "outlines"));
        let own = field!(around, self.values, "values");
        check_values(&own, |id| ModelKind::Drawing.knob(id))?;
        let mut values = shape.values().clone();
        values.extend(own);
        let outlines = shape.outlines().cloned();
        let mut shape = ModelShape::restored(ModelKind::Drawing, values, Default::default());
        if let Some(outlines) = outlines {
            shape = shape.with_outlines(outlines);
        }
        Ok(ModelPart {
            name: self.name,
            shape,
            place: field!(around, self.place, "place"),
        })
    }

    /// Чтение файла даёт детали одного вида, без ключей и привязок.
    fn write(model: &ModelPart) -> Self {
        let ModelPart { name, shape, place } = model;
        let no_outlines = || Outlines(Vec::new());
        // Вид у детали всегда один и тот же: говорить о нём незачем.
        let mut values = shape.values().clone();
        values.remove(&ShapeKnob::Form.id());
        Self {
            name: name.clone(),
            outlines: shape.outlines().map_or_else(no_outlines, Outlines::write),
            values: KnobValues::write(&values),
            place: Wire::write(place),
        }
    }
}

/// Файл, из которого пришла графика.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingFile {
    #[schemars(extend("x-content" = true, "x-rights" = ["read_files"]))]
    pub path: String,
    /// Отпечаток содержимого, прочитанного последним: шестнадцать шестнадцатеричных цифр.
    pub print: Print,
    /// Обновлять ли графику, когда файл меняется.
    pub is_followed: bool,
    /// Во сколько раз рисунок увеличили, чтобы он встал в кадр; в миллионных долях.
    pub scale_millionths: u64,
    /// Имена всех деталей. Детали, которая тут есть, а в графике нет, больше не хотят.
    #[schemars(extend("x-content" = true))]
    pub names: Vec<String>,
}

/// Шестьдесят четыре бита отпечатка. Числом JSON они потеряли бы младшие знаки.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Print(#[schemars(regex(pattern = r"^[0-9a-f]{16}$"))] pub String);

impl Wire for Print {
    type Model = u64;

    fn read(self, _: &Around<'_>) -> Result<u64, Fault> {
        let is_print = self.0.len() == 16 && self.0.bytes().all(|digit| digit.is_ascii_hexdigit());
        let print = is_print
            .then(|| u64::from_str_radix(&self.0, 16).ok())
            .flatten();
        print.ok_or_else(|| Fault::unreadable("print"))
    }

    fn write(model: &u64) -> Self {
        Self(format!("{model:016x}"))
    }
}

impl Wire for DrawingFile {
    type Model = ModelFile;

    fn read(self, around: &Around<'_>) -> Result<ModelFile, Fault> {
        Ok(ModelFile {
            path: self.path,
            print: field!(around, self.print, "print"),
            is_followed: self.is_followed,
            scale_millionths: self.scale_millionths.max(1),
            names: self.names,
        })
    }

    fn write(model: &ModelFile) -> Self {
        let ModelFile {
            path,
            print,
            is_followed,
            scale_millionths,
            names,
        } = model;
        Self {
            path: path.clone(),
            print: Wire::write(print),
            is_followed: *is_followed,
            scale_millionths: *scale_millionths,
            names: names.clone(),
        }
    }
}

mirror! {
    /// Прочитанный рисунок. Детали лежат снизу вверх.
    struct Drawing = ModelDrawing {
        name: String,
        file: DrawingFile,
        parts: Vec<DrawnPart>,
    }
}
