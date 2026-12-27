//! Фигуры: вид, ручки, контуры рисунка и клипы, которых фигура касается.
use super::{
    Around, Wire,
    amounts::FramePoint,
    field,
    ids::ClipRef,
    is_default,
    knobs::{KnobValues, check_values},
    mirror,
    physics::KnobTracks,
    tracking::Follow,
};
use crate::fault::Fault;
use document::model::{
    drawing::{
        Drawing as ModelDrawing, DrawingFile as ModelFile, DrawnPart as ModelPart,
        Origin as ModelOrigin,
    },
    shape::{Shape as ModelShape, ShapeKind as ModelKind},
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
    pub at: [f64; 2],
    #[serde(default, skip_serializing_if = "is_default")]
    pub before: [f64; 2],
    #[serde(default, skip_serializing_if = "is_default")]
    pub after: [f64; 2],
    /// Перо подняли: к этой точке линию от прошлой не ведут.
    #[serde(default, skip_serializing_if = "is_default")]
    pub lifts: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutlineTrack {
    pub knots: Vec<OutlineKnot>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub is_closed: bool,
}

/// Контуры, внутренность которых считают вместе: у буквы «о» их два.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OutlinePiece {
    pub tracks: Vec<OutlineTrack>,
    /// Дырка через раз, а не по направлению обхода.
    #[serde(default, skip_serializing_if = "is_default")]
    pub even_odd: bool,
}

/// Контуры рисунка вокруг его середины.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Outlines(pub Vec<OutlinePiece>);

impl Wire for Outlines {
    type Model = ModelOutlines;

    fn read(self, _: &Around<'_>) -> Result<ModelOutlines, Fault> {
        let knot = |knot: OutlineKnot| Knot {
            at: knot.at,
            before: knot.before,
            after: knot.after,
            lifts: knot.lifts,
        };
        let track = |track: OutlineTrack| Track {
            knots: track.knots.into_iter().map(knot).collect(),
            is_closed: track.is_closed,
        };
        let pieces = self.0.into_iter().map(|piece| ModelPiece {
            tracks: piece.tracks.into_iter().map(track).collect(),
            rule: if piece.even_odd {
                Rule::EvenOdd
            } else {
                Rule::Winding
            },
        });
        let outlines = ModelOutlines::restored(pieces.collect());
        outlines.ok_or_else(|| Fault::unreadable("outlines"))
    }

    fn write(model: &ModelOutlines) -> Self {
        let knot = |knot: &Knot| {
            let Knot {
                at,
                before,
                after,
                lifts,
            } = *knot;
            OutlineKnot {
                at,
                before,
                after,
                lifts,
            }
        };
        let track = |track: &Track| OutlineTrack {
            knots: track.knots.iter().map(knot).collect(),
            is_closed: track.is_closed,
        };
        let pieces = model.pieces().iter().map(|piece| OutlinePiece {
            tracks: piece.tracks.iter().map(track).collect(),
            even_odd: piece.rule == Rule::EvenOdd,
        });
        Self(pieces.collect())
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
    pub values: KnobValues,
    #[serde(default, skip_serializing_if = "KnobTracks::is_empty")]
    pub animation: KnobTracks,
    /// Контуры есть только у рисунка из файла.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outlines: Option<Outlines>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// Предметы, за которыми едут начало и конец линии.
    #[serde(default, skip_serializing_if = "is_untied")]
    pub ties: [Option<Follow>; 2],
    /// Титры, которые фигура облегает; разрезанный титр — всеми своими кусками.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wraps: Vec<Vec<ClipRef>>,
}

fn is_untied(ties: &[Option<Follow>; 2]) -> bool {
    ties.iter().all(Option::is_none)
}

impl Wire for Shape {
    type Model = ModelShape;

    fn read(self, around: &Around<'_>) -> Result<ModelShape, Fault> {
        let kind = self.kind.read(around)?;
        // Размер и подобное у новой фигуры — по кадру, как если бы её взяли из окна.
        let usual = ModelShape::fitting(kind, around.project.settings().frame_size());
        let mut values = usual.values().clone();
        let own = field!(around, self.values, "values");
        // Фигура помнит и ручки вида, которым была раньше.
        let described = |id| {
            let others = ModelKind::ALL.into_iter().chain([ModelKind::Drawing]);
            let mut knobs = [kind].into_iter().chain(others);
            knobs.find_map(|kind| kind.knob(id))
        };
        check_values(&own, described)?;
        values.extend(own);
        let animation = field!(around, self.animation, "animation");
        let shape = ModelShape::restored(kind, values, animation)
            .with_ties(field!(around, self.ties, "ties"))
            .with_wraps(field!(around, self.wraps, "wraps"));
        let shape = match field!(around, self.outlines, "outlines") {
            Some(outlines) => shape.with_outlines(outlines),
            None if kind == ModelKind::Drawing => {
                return Err(Fault::new(crate::reasons::FIELD_MISSING).inside("outlines"));
            }
            None => shape,
        };
        Ok(shape.with_origin(field!(around, self.origin, "origin")))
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

mirror! {
    /// Деталь прочитанного рисунка.
    struct DrawnPart = ModelPart {
        /// Имя из файла, единственное в рисунке.
        name: String,
        shape: Shape,
        /// Место середины от середины кадра.
        place: FramePoint,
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
