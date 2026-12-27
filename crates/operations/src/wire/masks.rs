//! Маски: фигура, ручки, контур и вырезанный предмет.
use super::{
    Around, Wire,
    amounts::{ClipPoint, Percent, Plain, Point, Share},
    field,
    ids::EffectRef,
    is_default,
    knobs::schema_of_numbers,
    leads::{is_on, on},
    mirror,
    time::SourceMoment,
};
use crate::{fault::Fault, reasons};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use document::model::mask::{
    Contour as ModelContour, ContourPoint as ModelPoint, MaskOwner as ModelOwner, MaskParameter,
    MaskShape as ModelShape, MaskTemplate as ModelTemplate, MaskValues as ModelValues,
    ObjectFix as ModelFix, SeenCells,
};
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap};

mirror! {
    /// Чья это маска.
    enum MaskOwner = ModelOwner {
        Clip,
        /// Форма, которую клип показывает другим: на неё садятся частицы, за неё они уходят. Самого клипа не режет.
        Silhouette,
        Effect(effect: EffectRef),
    }
}

mirror! {
    enum MaskShape = document::model::mask::MaskShape {
        /// Вырезанный предмет: где он на каждом кадре, находит сеть.
        Object,
        Ellipse,
        Rectangle,
        /// Делит кадр прямой: видно половину над ней.
        Line,
        Contour,
        /// Точки похожего цвета. Бывает только у эффекта.
        Color,
    }
}

mirror! {
    /// Что маска делает с теми, что стоят в списке раньше неё.
    #[derive(Copy, Default)]
    enum MaskOperation = document::model::mask::MaskOperation {
        #[default]
        Add,
        Subtract,
        /// Остаётся только общее место.
        Intersect,
    }
}

mirror! {
    /// К чему приклеена маска.
    #[derive(Copy, Default)]
    enum MaskAnchor = document::model::mask::MaskAnchor {
        /// Двигается, растёт и поворачивается вместе с клипом.
        #[default]
        Clip,
        /// Стоит в кадре: клип двигается под ней.
        Frame,
    }
}

mirror! {
    /// Выключатели маски: то, что не меняется со временем.
    struct MaskSettings = document::model::mask::MaskSettings {
        #[serde(default = "on", skip_serializing_if = "is_on")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        enabled: bool,
        #[serde(default, skip_serializing_if = "is_default")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        operation: MaskOperation,
        #[serde(default, skip_serializing_if = "is_default")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        anchor: MaskAnchor,
        /// Действует всё, кроме фигуры.
        #[serde(default, skip_serializing_if = "is_default")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        inverted: bool,
    }
}

impl Default for MaskSettings {
    fn default() -> Self {
        Self::write(&document::model::mask::MaskSettings::default())
    }
}

/// Имя ручки маски.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct MaskKnob(pub String);

impl MaskKnob {
    fn parameter(&self) -> Result<MaskParameter, Fault> {
        let unknown = || Fault::new(reasons::KNOB_UNKNOWN).with("got", self.0.as_str());
        MaskParameter::from_key(&self.0).ok_or_else(unknown)
    }
}

/// Постоянные значения ручек маски по именам: «width», «feather», «opacity».
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MaskValues(pub BTreeMap<MaskKnob, Plain>);

impl JsonSchema for MaskValues {
    fn schema_name() -> Cow<'static, str> {
        "MaskValues".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        // Форма контура — не число: её пишут точками.
        let knobs = MaskParameter::ALL.iter();
        let knobs = knobs.filter(|own| **own != MaskParameter::Path);
        let knobs = knobs.map(|own| (own.key(), own.described().knob()));
        let about = "Постоянные значения ручек маски по именам. У каждой фигуры ручки свои.";
        let mut schema = schema_of_numbers(about, knobs);
        schema.insert("x-knobs".to_owned(), true.into());
        schema
    }
}

impl MaskValues {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Wire for MaskValues {
    type Model = Vec<(MaskParameter, f32)>;

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        let read = |(name, value): (MaskKnob, Plain)| {
            let entry = name
                .parameter()
                .and_then(|own| Ok((own, value.read(around)?)));
            entry.map_err(|fault| fault.inside(&name.0))
        };
        let mut values: Self::Model = self.0.into_iter().map(read).collect::<Result<_, _>>()?;
        // Порядок показа: так же перечисляет ручки сам документ.
        values.sort_by_key(|(parameter, _)| *parameter);
        Ok(values)
    }

    fn write(model: &Self::Model) -> Self {
        let named = |(parameter, value): &(MaskParameter, f32)| {
            (MaskKnob(parameter.key().to_owned()), Plain(*value))
        };
        Self(model.iter().map(named).collect())
    }
}

/// Точка контура: место от середины маски и изгибы от самой точки. У угла изгибов нет.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContourPoint {
    pub at: ClipPoint,
    /// Изгиб со стороны предыдущей точки.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub before: ClipPoint,
    /// Изгиб в сторону следующей точки.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub after: ClipPoint,
}

impl Wire for ContourPoint {
    type Model = ModelPoint;

    fn read(self, around: &Around<'_>) -> Result<ModelPoint, Fault> {
        Ok(ModelPoint {
            position: field!(around, self.at, "at"),
            handle_in: field!(around, self.before, "before"),
            handle_out: field!(around, self.after, "after"),
        })
    }

    fn write(model: &ModelPoint) -> Self {
        let ModelPoint {
            position,
            handle_in,
            handle_out,
        } = model;
        Self {
            at: Point::write(position),
            before: Point::write(handle_in),
            after: Point::write(handle_out),
        }
    }
}

/// Замкнутая линия: точки по порядку обхода, не меньше трёх.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Contour(pub Vec<ContourPoint>);

impl Contour {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Wire for Contour {
    type Model = ModelContour;

    fn read(self, around: &Around<'_>) -> Result<ModelContour, Fault> {
        // Пустой контур есть у всех фигур, кроме самого контура.
        if self.is_empty() {
            return Ok(ModelContour::default());
        }
        let points = self.0.read(around)?;
        ModelContour::new(points).ok_or_else(|| Fault::unreadable("contour"))
    }

    fn write(model: &ModelContour) -> Self {
        Self(model.points().iter().map(ContourPoint::write).collect())
    }
}

mirror! {
    /// Правка числа точек. Действует на все позы сразу.
    enum ContourEdit = document::model::mask::ContourEdit {
        /// Точка на стороне, которая начинается в `side`, с нуля.
        Insert {
            side: usize,
            /// Доля пути по стороне.
            share: Share,
        },
        Remove { index: usize },
    }
}

mirror! {
    /// Чем точка приходится предмету.
    enum ClueSide = document::model::mask::ClueSide {
        Object,
        /// Лишнее: этого в маске быть не должно.
        Extra,
    }
}

mirror! {
    /// Точка, которой показали предмет.
    struct ObjectClue = document::model::mask::ObjectClue {
        /// В долях сторон кадра файла.
        at: [Share; 2],
        side: ClueSide,
    }
}

/// Точки, которыми показали предмет.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ObjectClues(pub Vec<ObjectClue>);

impl ObjectClues {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Wire for ObjectClues {
    type Model = Vec<document::model::mask::ObjectClue>;

    /// Сначала точки самого предмета, потом лишнего: в этом порядке их хранит файл, а для сети он ничего не значит.
    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        let mut clues = self.0.read(around)?;
        clues.sort_by_key(|clue| clue.side == document::model::mask::ClueSide::Extra);
        Ok(clues)
    }

    fn write(model: &Self::Model) -> Self {
        Self(Wire::write(model))
    }
}

mirror! {
    /// Каким сделать край предмета.
    #[derive(Copy, Default)]
    enum ObjectEdge = document::model::mask::ObjectEdge {
        /// Чёткий: предметы, техника, силуэты.
        Hard,
        #[default]
        Soft,
        /// Волосы, шерсть, ветки.
        Hair,
    }
}

mirror! {
    /// Что делает мазок.
    enum FixAction = document::model::mask::FixAction {
        Add,
        Remove,
        /// Здесь тонкие волосы: сеть посмотрит внимательнее.
        Hair,
    }
}

mirror! {
    /// Чем проведена правка. Длины — в долях высоты кадра файла.
    enum FixFigure = document::model::mask::FixFigure {
        /// Кисть.
        Brush {
            /// Половина ширины.
            reach: Share,
        },
        /// Край утянули на новое место.
        Pulled {
            /// Как далеко край вправе уйти от линии к настоящему краю предмета.
            snap: Share,
        },
    }
}

mirror! {
    struct FixStroke = document::model::mask::FixStroke {
        action: FixAction,
        figure: FixFigure,
        /// В долях сторон кадра файла.
        points: Vec<[Share; 2]>,
    }
}

/// Кадр предмета, поправленный руками.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectFix {
    /// Время файла, а не клипа.
    pub at: SourceMoment,
    /// Клеток в стороне формы.
    pub side: u32,
    /// Форма до правки: доля предмета в каждой клетке, байт на клетку, в base64.
    #[schemars(extend("contentEncoding" = "base64"))]
    pub cells: String,
    /// Мазки по порядку: следующий ложится поверх прежних.
    pub strokes: Vec<FixStroke>,
}

impl Wire for ObjectFix {
    type Model = ModelFix;

    fn read(self, around: &Around<'_>) -> Result<ModelFix, Fault> {
        let broken = || Fault::unreadable("cells").inside("cells");
        let cells = STANDARD.decode(&self.cells).map_err(|_| broken())?;
        Ok(ModelFix {
            at: field!(around, self.at, "at"),
            shape: SeenCells::new(self.side, cells).ok_or_else(broken)?,
            strokes: field!(around, self.strokes, "strokes"),
        })
    }

    fn write(model: &ModelFix) -> Self {
        let ModelFix { at, shape, strokes } = model;
        Self {
            at: Wire::write(at),
            side: shape.side(),
            cells: STANDARD.encode(shape.shares()),
            strokes: Wire::write(strokes),
        }
    }
}

mirror! {
    /// Как человек показал предмет, который надо вырезать.
    struct MaskObject = document::model::mask::MaskObject {
        /// Кадр файла, на котором предмет показали: время исходника, а не клипа.
        shown_at: SourceMoment,
        /// Рамка вокруг предмета: левый, верхний, правый и нижний край в долях кадра.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<[Share; 4]>,
        #[serde(default, skip_serializing_if = "ObjectClues::is_empty")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        clues: ObjectClues,
        /// Какое из прочтений сети выбрал человек. Не названо — решает сеть.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reading: Option<u8>,
        #[serde(default, skip_serializing_if = "is_default")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        edge: ObjectEdge,
        /// Кадры, поправленные руками, по порядку времени файла.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        fixes: Vec<ObjectFix>,
    }
}

/// Новая маска. Неназванное — как у маски, которую редактор поставил бы посередине.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaskTemplate {
    pub shape: MaskShape,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub settings: MaskSettings,
    #[serde(default, skip_serializing_if = "MaskValues::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub values: MaskValues,
    /// Нужен только контуру.
    #[serde(default, skip_serializing_if = "Contour::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub contour: Contour,
    /// Нужен только вырезанному предмету.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<MaskObject>,
}

impl Wire for MaskTemplate {
    type Model = ModelTemplate;

    fn read(self, around: &Around<'_>) -> Result<ModelTemplate, Fault> {
        let shape = self.shape.read(around)?;
        let frame = around.project.settings().frame_size();
        let frame = (frame.width() as f32, frame.height() as f32);
        let mut template = ModelTemplate::centered(shape, frame);
        // Ручка, которой у этой фигуры нет, стоит на заводском: файл проекта её не хранит.
        for parameter in MaskParameter::ALL {
            if !parameter.belongs_to(shape) {
                let usual = ModelValues::default().get(parameter);
                template.values = template.values.with(parameter, usual);
            }
        }
        for (parameter, value) in field!(around, self.values, "values") {
            // Чужую ручку файл не сохранил бы: «hue» есть только у маски по цвету.
            if !parameter.belongs_to(shape) {
                let strange = Fault::new(reasons::KNOB_UNKNOWN).inside(parameter.key());
                return Err(strange.inside("values"));
            }
            template.values = template.values.with(parameter, value);
        }
        template.settings = field!(around, self.settings, "settings");
        template.contour = field!(around, self.contour, "contour");
        template.object = field!(around, self.object, "object");
        Ok(template)
    }

    fn write(model: &ModelTemplate) -> Self {
        let ModelTemplate {
            shape,
            settings,
            values,
            contour,
            object,
        } = model;
        Self {
            shape: MaskShape::write(shape),
            settings: MaskSettings::write(settings),
            values: all_values(*shape, values),
            contour: Contour::write(contour),
            object: Wire::write(object),
        }
    }
}

/// Все ручки маски такой фигуры. Форма контура ручкой только числится: она хранится точками.
pub(crate) fn all_values(shape: ModelShape, values: &ModelValues) -> MaskValues {
    let all = MaskParameter::ALL.into_iter();
    let own = all.filter(|parameter| parameter.belongs_to(shape));
    let numbers = own.filter(|parameter| *parameter != MaskParameter::Path);
    let named: Vec<_> = numbers
        .map(|parameter| (parameter, values.get(parameter)))
        .collect();
    MaskValues::write(&named)
}

/// Проценты сглаживания и подобного: прижимаются к пределам шкалы.
pub(super) fn whole_percent(value: Percent, around: &Around<'_>) -> Result<f32, Fault> {
    Ok(value.read(around)?.clamp(0.0, 100.0))
}
