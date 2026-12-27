//! Титры: текст, начертание, цвета, места строк и времена слов.
use super::{
    Around, Wire,
    amounts::{Counted, Percent, Plain},
    field, is_default,
    knobs::schema_of_numbers,
    mirror,
    motions::MotionKind,
    time::ClipMoment,
    tracks::{NumberTracks, tracks_of_numbers},
};
use crate::{fault::Fault, reasons};
use document::model::{
    pivot::PivotSpot,
    text::{
        FontChange as ModelFont, TextColor as ModelColor, TextEdit as ModelEdit,
        TextInk as ModelInk, TextLayer as ModelLayer, TextParameter, TextPart as ModelPart,
        TextParts, TextPresentation, TextStyle as ModelStyle, TextTemplate as ModelTemplate,
        WordTime as ModelWord, WordTimes,
    },
};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap, ops::Range};

/// Цвет: «#ff8000» или с непрозрачностью «#ff8000cc».
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Color(pub String);

impl Color {
    fn channels(&self) -> Option<[u8; 4]> {
        let digits = self.0.strip_prefix('#')?;
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        let channel = |index: usize| {
            let pair = digits.get(index * 2..index * 2 + 2)?;
            u8::from_str_radix(pair, 16).ok()
        };
        match digits.len() {
            6 => Some([channel(0)?, channel(1)?, channel(2)?, u8::MAX]),
            8 => Some([channel(0)?, channel(1)?, channel(2)?, channel(3)?]),
            _ => None,
        }
    }

    pub(super) fn of([red, green, blue, alpha]: [u8; 4]) -> Self {
        let alpha = if alpha == u8::MAX {
            String::new()
        } else {
            format!("{alpha:02x}")
        };
        Self(format!("#{red:02x}{green:02x}{blue:02x}{alpha}"))
    }

    pub(super) fn read_channels(&self) -> Result<[u8; 4], Fault> {
        self.channels().ok_or_else(|| Fault::unreadable("color"))
    }
}

impl JsonSchema for Color {
    fn schema_name() -> Cow<'static, str> {
        "Color".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Цвет sRGB: «#ff8000» или с непрозрачностью «#ff8000cc».",
            "type": "string", "pattern": "^#([0-9a-fA-F]{6}|[0-9a-fA-F]{8})$",
        })
    }
}

impl Wire for Color {
    type Model = ModelColor;

    fn read(self, _: &Around<'_>) -> Result<ModelColor, Fault> {
        let [red, green, blue, alpha] = self.read_channels()?;
        Ok(ModelColor::rgba(red, green, blue, alpha))
    }

    fn write(model: &ModelColor) -> Self {
        Self::of([model.red(), model.green(), model.blue(), model.alpha()])
    }
}

/// Отрезок текста в байтах UTF-8: начало входит, конец — нет. Резать букву пополам нельзя.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-text-range" = true))]
pub struct TextRange {
    #[schemars(extend("x-unit" = "utf8_bytes"))]
    pub start: usize,
    #[schemars(extend("x-unit" = "utf8_bytes"))]
    pub end: usize,
}

impl Wire for TextRange {
    type Model = Range<usize>;

    fn read(self, _: &Around<'_>) -> Result<Range<usize>, Fault> {
        Ok(self.start..self.end)
    }

    fn write(model: &Range<usize>) -> Self {
        Self {
            start: model.start,
            end: model.end,
        }
    }
}

mirror! {
    /// Что поменять в начертании.
    enum FontChange = ModelFont {
        #[schemars(extend("x-content" = true))]
        Family(family: String),
        /// 400 — обычный, 700 — жирный.
        Weight(weight: u16),
        Italic(is_italic: bool),
    }
}

mirror! {
    /// Часть оформления, которую включают отдельно.
    #[derive(Copy, Eq, PartialOrd, Ord)]
    enum TextLayer = ModelLayer {
        Gradient,
        Outline,
        Glow,
        Shadow,
        Plate,
        /// Слово, которое сейчас звучит.
        Spoken,
    }
}

const LAYERS: [ModelLayer; 6] = [
    ModelLayer::Gradient,
    ModelLayer::Outline,
    ModelLayer::Glow,
    ModelLayer::Shadow,
    ModelLayer::Plate,
    ModelLayer::Spoken,
];

mirror! {
    /// Какой из цветов титра меняется.
    enum TextInk = ModelInk {
        Fill,
        Layer(layer: TextLayer),
    }
}

mirror! {
    enum TextAlignment = document::model::text::TextAlignment { Left, Center, Right }
}

mirror! {
    /// Что происходит со слишком длинной строкой.
    #[derive(Copy, Default)]
    enum Overflow = document::model::text::Overflow {
        /// Строка переносится.
        #[default]
        Wrap,
        /// Буквы ужимаются до предела, и только потом строка переносится.
        Shrink,
        /// Строка идёт дальше, хоть за край кадра.
        Free,
    }
}

mirror! {
    /// На что делится подложка.
    enum PlateShape = document::model::text::PlateShape { Block, Line, Word }
}

mirror! {
    /// Чем выделяется звучащее слово.
    enum SpokenShape = document::model::text::SpokenShape {
        /// Цветом букв самого слова.
        Letters,
        /// Цветом всего уже сказанного.
        Said,
        /// Подложкой под словом.
        Plate,
    }
}

/// Угол, сторона или середина того, что у клипа видно.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    /// −1 — слева, 0 — посередине, 1 — справа.
    #[schemars(range(min = -1, max = 1))]
    pub across: i8,
    /// −1 — сверху, 0 — посередине, 1 — снизу.
    #[schemars(range(min = -1, max = 1))]
    pub down: i8,
}

impl Wire for Spot {
    type Model = PivotSpot;

    fn read(self, _: &Around<'_>) -> Result<PivotSpot, Fault> {
        PivotSpot::restored([self.across, self.down]).ok_or_else(|| Fault::unreadable("spot"))
    }

    fn write(model: &PivotSpot) -> Self {
        let [across, down] = model.sides();
        Self { across, down }
    }
}

/// Имя ручки титра: «size», «letter_spacing».
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct TextKnob(pub String);

impl TextKnob {
    pub(super) fn parameter(&self) -> Result<TextParameter, Fault> {
        let unknown = || Fault::new(reasons::KNOB_UNKNOWN).with("got", self.0.as_str());
        TextParameter::from_key(&self.0).ok_or_else(unknown)
    }

    pub(super) fn of(parameter: TextParameter) -> Self {
        Self(parameter.key().to_owned())
    }
}

/// Постоянные значения ручек титра по именам.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TextValues(pub BTreeMap<TextKnob, Plain>);

impl JsonSchema for TextValues {
    fn schema_name() -> Cow<'static, str> {
        "TextValues".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let knobs = TextParameter::ALL.iter();
        let knobs = knobs.map(|own| (own.key(), own.described().knob()));
        let mut schema = schema_of_numbers("Постоянные значения ручек титра по именам.", knobs);
        schema.insert("x-knobs".to_owned(), true.into());
        schema
    }
}

impl Wire for TextValues {
    type Model = Vec<(TextParameter, f32)>;

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        let read = |(name, value): (TextKnob, Plain)| {
            let entry = name
                .parameter()
                .and_then(|own| Ok((own, value.read(around)?)));
            entry.map_err(|fault| fault.inside(&name.0))
        };
        let mut values: Self::Model = self.0.into_iter().map(read).collect::<Result<_, _>>()?;
        values.sort_by_key(|(parameter, _)| *parameter);
        Ok(values)
    }

    fn write(model: &Self::Model) -> Self {
        let named =
            |(parameter, value): &(TextParameter, f32)| (TextKnob::of(*parameter), Plain(*value));
        Self(model.iter().map(named).collect())
    }
}

/// Начертание букв.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Font {
    #[schemars(extend("x-content" = true))]
    pub family: String,
    /// 400 — обычный, 700 — жирный.
    pub weight: u16,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub italic: bool,
}

/// Вид титра целиком. Неназванное — как у нового титра.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TextStyle {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<Font>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alignment: Option<TextAlignment>,
    pub values: TextValues,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Color>,
    /// Цвета частей оформления, в том числе выключенных.
    pub colors: BTreeMap<TextLayer, Color>,
    /// Включённые части оформления.
    pub layers: Vec<TextLayer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plate: Option<PlateShape>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spoken: Option<SpokenShape>,
    #[serde(skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub overflow: Overflow,
    /// За какую точку держать текст. Не названа — по выравниванию.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<Spot>,
    /// С какого числа ведёт счётчик. Не названо — число в тексте стоит, как написано.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counts_from: Option<Counted<f64>>,
}

/// Непрозрачность частей лежит в их цветах: отдельно её не пишут.
fn is_in_color(parameter: TextParameter) -> bool {
    use TextParameter::{
        FillOpacity, GlowOpacity, OutlineOpacity, PlateOpacity, ShadowOpacity, SpokenOpacity,
    };
    matches!(
        parameter,
        FillOpacity | OutlineOpacity | GlowOpacity | ShadowOpacity | PlateOpacity | SpokenOpacity
    )
}

impl TextStyle {
    /// Вид нового титра или субтитра, в котором изменено названное. Размер букв у него — по кадру проекта.
    pub(super) fn read_as(
        self,
        kind: document::model::text::TextKind,
        around: &Around<'_>,
    ) -> Result<ModelStyle, Fault> {
        let fresh = TextPresentation::new(kind, ModelStyle::default());
        let fresh = fresh.fitted_to(around.project.settings().frame_size());
        let mut style = fresh.style().clone();
        if let Some(font) = self.font {
            style.format.font.family = font.family;
            style.format.font.weight = font.weight;
            style.format.font.italic = font.italic;
        }
        if let Some(alignment) = self.alignment.read(around)? {
            style.format.alignment = alignment;
        }
        // Цвета раньше ручек: непрозрачность, названная ручкой, меняет уже новый цвет.
        if let Some(fill) = field!(around, self.fill, "fill") {
            style.look.set_ink(ModelInk::Fill, fill);
        }
        for (layer, color) in self.colors {
            let layer = layer.read(around)?;
            let color = color.read(around).map_err(|fault| fault.inside("colors"))?;
            style.look.set_ink(ModelInk::Layer(layer), color);
        }
        for (parameter, value) in field!(around, self.values, "values") {
            parameter.write(&mut style, value);
        }
        for layer in self.layers.read(around)? {
            style.look.switch(layer, true);
        }
        if let Some(shape) = self.plate.read(around)? {
            style.look.plate.shape = shape;
        }
        if let Some(shape) = self.spoken.read(around)? {
            style.look.spoken.shape = shape;
        }
        style.room.overflow = self.overflow.read(around)?;
        style.room.hold = field!(around, self.hold, "hold");
        if let Some(from) = field!(around, self.counts_from, "counts_from") {
            (style.counter.enabled, style.counter.from) = (true, from);
        }
        Ok(style)
    }
}

impl Wire for TextStyle {
    type Model = ModelStyle;

    fn read(self, around: &Around<'_>) -> Result<ModelStyle, Fault> {
        self.read_as(document::model::text::TextKind::Title, around)
    }

    fn write(model: &ModelStyle) -> Self {
        let (font, look) = (&model.format.font, &model.look);
        let values = TextParameter::ALL.into_iter();
        let values = values.filter(|parameter| !is_in_color(*parameter));
        let values: Vec<_> = values
            .map(|parameter| (parameter, parameter.read(model)))
            .collect();
        let color = |layer| Color::write(&look.ink(ModelInk::Layer(layer)));
        Self {
            font: Some(Font {
                family: font.family.clone(),
                weight: font.weight,
                italic: font.italic,
            }),
            alignment: Some(TextAlignment::write(&model.format.alignment)),
            values: TextValues::write(&values),
            fill: Some(Color::write(&look.ink(ModelInk::Fill))),
            colors: LAYERS
                .into_iter()
                .map(|layer| (TextLayer::write(&layer), color(layer)))
                .collect(),
            layers: LAYERS
                .into_iter()
                .filter(|layer| look.is_on(*layer))
                .map(|layer| TextLayer::write(&layer))
                .collect(),
            plate: Some(PlateShape::write(&look.plate.shape)),
            spoken: Some(SpokenShape::write(&look.spoken.shape)),
            overflow: Overflow::write(&model.room.overflow),
            hold: Wire::write(&model.room.hold),
            counts_from: model.counter.enabled.then_some(Counted(model.counter.from)),
        }
    }
}

/// Отрезок текста со своим видом. Названо только то, чем он отличается от титра.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextPart {
    pub range: TextRange,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    /// Размер относительно общего.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<Percent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
}

impl Wire for TextPart {
    type Model = ModelPart;

    fn read(self, around: &Around<'_>) -> Result<ModelPart, Fault> {
        Ok(ModelPart {
            range: self.range.read(around)?,
            style: document::model::text::PartStyle {
                family: self.family,
                weight: self.weight,
                italic: self.italic,
                size: field!(around, self.size, "size"),
                color: field!(around, self.color, "color"),
            },
        })
    }

    fn write(model: &ModelPart) -> Self {
        let style = &model.style;
        Self {
            range: TextRange::write(&model.range),
            family: style.family.clone(),
            weight: style.weight,
            italic: style.italic,
            size: Wire::write(&style.size),
            color: Wire::write(&style.color),
        }
    }
}

mirror! {
    /// Отрезок текста и время от начала клипа, за которое его произносят.
    struct WordTime = ModelWord {
        text: TextRange,
        /// Может быть и раньше начала клипа.
        start: ClipMoment,
        end: ClipMoment,
    }
}

/// Для чего титр.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextKind {
    #[default]
    Title,
    /// Субтитр, набранный руками.
    Subtitle,
    /// Субтитр из распознанной речи.
    AutomaticSubtitle,
}

impl TextKind {
    pub(crate) const fn model(self) -> document::model::text::TextKind {
        use document::model::text::{SubtitleOrigin, TextKind as Model};
        match self {
            Self::Title => Model::Title,
            Self::Subtitle => Model::Subtitle {
                origin: SubtitleOrigin::Manual,
            },
            Self::AutomaticSubtitle => Model::Subtitle {
                origin: SubtitleOrigin::Automatic,
            },
        }
    }
}

impl Wire for TextKind {
    type Model = document::model::text::TextKind;

    fn read(self, _: &Around<'_>) -> Result<Self::Model, Fault> {
        Ok(self.model())
    }

    fn write(model: &Self::Model) -> Self {
        use document::model::text::{SubtitleOrigin, TextKind as Model};
        match model {
            Model::Title => Self::Title,
            Model::Subtitle {
                origin: SubtitleOrigin::Manual,
            } => Self::Subtitle,
            Model::Subtitle {
                origin: SubtitleOrigin::Automatic,
            } => Self::AutomaticSubtitle,
        }
    }
}

/// Оформление титра вместе с частями, ключами и временами слов. Сам текст лежит рядом.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["text.range_wrong"]))]
pub struct TextDesign {
    #[serde(skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub kind: TextKind,
    pub style: TextStyle,
    /// Отрезки со своим видом по порядку, без наложений.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<TextPart>,
    #[serde(skip_serializing_if = "NumberTracks::is_empty")]
    pub animation: NumberTracks,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<WordTime>,
}

impl TextDesign {
    /// Отрезки и времена слов проверяются по тексту, к которому относятся.
    pub(super) fn read_for(
        self,
        text: &str,
        around: &Around<'_>,
    ) -> Result<TextPresentation, Fault> {
        let kind = self.kind.read(around)?;
        let parts = field!(around, self.parts, "parts");
        let parts = TextParts::restore(parts, text)
            .ok_or_else(|| Fault::new(reasons::TEXT_RANGE_WRONG).inside("parts"))?;
        let words = field!(around, self.words, "words");
        let words = WordTimes::restore(words, text)
            .ok_or_else(|| Fault::new(reasons::TEXT_RANGE_WRONG).inside("words"))?;
        let name = |name: &str| TextKnob(name.to_owned()).parameter();
        let tracks = self.animation.read_with(name, around);
        let tracks = tracks.map_err(|fault| fault.inside("animation"))?;
        let style = self.style.read_as(kind, around);
        let style = style.map_err(|fault| fault.inside("style"))?;
        Ok(TextPresentation::new(kind, style)
            .with_parts(parts)
            .with_words(words)
            .with_keyframes(tracks))
    }

    pub(crate) fn write(model: &TextPresentation) -> Self {
        Self {
            kind: TextKind::write(&model.kind()),
            style: TextStyle::write(model.style()),
            parts: model
                .parts()
                .as_slice()
                .iter()
                .map(TextPart::write)
                .collect(),
            animation: tracks_of_numbers(model.keyframes(), TextParameter::key),
            words: model
                .words()
                .as_slice()
                .iter()
                .map(WordTime::write)
                .collect(),
        }
    }
}

/// Готовый вид титра. Размер и выравнивание остаются свои, движения вида берёт клип.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextTemplate {
    pub name: String,
    pub style: TextStyle,
    /// Пустой список не снимает движений, которые у титра уже есть.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motions: Vec<MotionKind>,
}

impl Wire for TextTemplate {
    type Model = ModelTemplate;

    fn read(self, around: &Around<'_>) -> Result<ModelTemplate, Fault> {
        Ok(ModelTemplate {
            name: self.name,
            style: field!(around, self.style, "style"),
            motions: field!(around, self.motions, "motions"),
        })
    }

    fn write(model: &ModelTemplate) -> Self {
        let ModelTemplate {
            name,
            style,
            motions,
        } = model;
        Self {
            name: name.clone(),
            style: Wire::write(style),
            motions: Wire::write(motions),
        }
    }
}

mirror! {
    /// Правка титра: его текст, вид или часть.
    enum TextEdit = ModelEdit {
        /// Новый текст целиком; слова со своим видом находят своё место сами.
        Write(text: String),
        /// Замена отрезка.
        Replace { range: TextRange, with: String },
        Font(change: FontChange),
        /// Постоянные значения ручек.
        Values(values: TextValues),
        Ink { ink: TextInk, color: Color },
        Switch { layer: TextLayer, on: bool },
        Align(alignment: TextAlignment),
        /// Вести число в тексте от этого значения; `null` — число стоит, как написано.
        Count(from: Option<Counted<f64>>),
        Overflow(overflow: Overflow),
        /// За какую точку держать текст; `null` — по выравниванию.
        Hold(spot: Option<Spot>),
        Plate(shape: PlateShape),
        Spoken(shape: SpokenShape),
        /// Начертание отрезка.
        PartFont { range: TextRange, change: FontChange },
        /// Размер отрезка относительно общего.
        PartSize { range: TextRange, percent: Percent },
        PartColor { range: TextRange, color: Color },
        /// Отрезок снова выглядит как весь титр.
        ResetPart { range: TextRange },
        /// Готовый или сохранённый вид.
        Dress(template: Box<TextTemplate>),
    }
}
