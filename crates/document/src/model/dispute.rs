//! Единицы спора: о чём двое не договорились бы, правя документ одновременно, а что вправе менять порознь.
//!
//! По умолчанию спорят об объекте целиком вместе с тем, чем он владеет. Независимые части названы здесь явно, по одному
//! описанию на вид объекта ([`part_of`]). Им пользуются все, кто сводит правки: устаревшая правка, отмена чужой работы и
//! слияние веток. Новая независимая часть приходит сюда вместе со своим тестом (`editor/tests/pairs.rs`).
//!
//! Правка занимает части по-разному. Записанное она меняет, а на остальное лишь опирается: переход стоит на краях двух
//! клипов. Двое, которые на одно и то же опираются, друг другу не мешают; мешает запись.
use crate::model::{
    difference::{DocumentObject, ObjectChange, Property},
    instrument::KIND as INSTRUMENT_KIND,
    knobs,
    music::{KEY, METER, TEMPO},
    performance::{INSTRUMENT, PLAYS},
    project::Place,
    text::{KIND, LETTERS, PARTS, TEXT, TextParameter, WORDS},
    time::Time,
};
use property::Id;
use std::collections::{BTreeSet, HashMap};

/// Часть объекта, о которой спорят.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    /// Объект целиком: его создали, убрали или сменили в нём то, чему отдельного имени нет.
    Whole,
    /// Независимая часть под своим именем.
    Named(&'static str),
    /// Ручка: кто её ведёт, постоянное значение и строение кривой. Первой названа часть клипа, у своих ручек она пустая.
    Knob(&'static str, Id),
    /// Один ключ ручки. Ключи в разных местах независимы, пока строение кривой прежнее.
    Key(&'static str, Id, Time),
}

impl Part {
    /// Одно ли это место в глазах спорящих.
    fn meets(self, other: Self) -> bool {
        self == other || self == Self::Whole || other == Self::Whole
    }
}

/// Часть объекта вместе с местом: один клип в двух видах графики и в двух форматах кадра — разные настройки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Unit {
    pub object: DocumentObject,
    pub place: Place,
    pub part: Part,
}

impl Unit {
    /// Часть, которой принадлежит свойство объекта: по ней спорят, как бы подробно его ни назвали.
    pub fn of_property(object: DocumentObject, place: Place, property: Property) -> Self {
        Self {
            object,
            place,
            part: part_of(object, property),
        }
    }

    /// Ручка, которой принадлежит ключ. Остальное — само по себе.
    #[must_use]
    pub fn curve(self) -> Self {
        let part = match self.part {
            Part::Key(of, knob, _) => curve_of(self.object, of, knob),
            part => part,
        };
        Self { part, ..self }
    }
}

/// Как правка занимает часть документа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hold {
    Writes,
    /// Завела сам объект. Класть на него после этого можно: спорят с тем, кто его убирает.
    Creates,
    /// Стоит на ней, но не меняет.
    LeansOn,
}

impl Hold {
    pub const fn is_write(self) -> bool {
        matches!(self, Self::Writes | Self::Creates)
    }
}

/// Часть документа, которую заняла правка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub unit: Unit,
    pub hold: Hold,
    /// Кому объект принадлежит: эффект — клипу, клип — составному клипу. Убрать хозяина — убрать и его. Дорожка хозяйка только
    /// тому клипу, который на неё положила эта самая правка.
    pub holders: Vec<DocumentObject>,
}

impl Claim {
    /// На часть лишь смотрят: спорит с этим только запись.
    pub(crate) const fn reading(unit: Unit) -> Self {
        Self {
            unit,
            hold: Hold::LeansOn,
            holders: Vec::new(),
        }
    }

    pub fn disputes(&self, other: &Self) -> bool {
        if !self.hold.is_write() && !other.hold.is_write() {
            return false;
        }
        let (own, others) = (&self.unit, &other.unit);
        let is_whole = |claim: &Self| claim.unit.part == Part::Whole;
        if own.object == others.object {
            // Созданное и убранное одинаково есть или нет во всех видах и форматах.
            let is_one_place = own.place == others.place || is_whole(self) || is_whole(other);
            return is_one_place && own.part.meets(others.part);
        }
        let takes_away = |holder: &Self, held: &Self| {
            let is_new = holder.hold == Hold::Creates;
            is_whole(holder) && !is_new && held.holders.contains(&holder.unit.object)
        };
        takes_away(self, other) || takes_away(other, self)
    }
}

/// Перемена одного объекта, как её записывают: подробно и без выведенного из остального.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Written {
    pub(crate) object: DocumentObject,
    pub(crate) place: Place,
    pub(crate) change: ObjectChange,
    pub(crate) holders: Vec<DocumentObject>,
    /// На что перемена опирается у других объектов и в других местах.
    pub(crate) leans: Vec<Unit>,
}

impl Written {
    /// Та же перемена по одному свойству.
    pub(crate) fn one_by_one(self) -> impl Iterator<Item = Self> {
        let changes = match &self.change {
            ObjectChange::Changed(properties) => {
                let properties = properties.iter();
                properties
                    .map(|property| ObjectChange::Changed(vec![*property]))
                    .collect()
            }
            whole @ (ObjectChange::Created | ObjectChange::Removed) => vec![whole.clone()],
        };
        changes.into_iter().map(move |change| Self {
            change,
            ..self.clone()
        })
    }

    /// Части, которые перемена меняет. Кривая названа целиком: каких ключей в ней не хватает, здесь не важно.
    pub(crate) fn written_units(&self) -> BTreeSet<Unit> {
        let claims = self.clone().claims().into_iter();
        let written = claims.filter(|claim| claim.hold.is_write());
        written.map(|claim| claim.unit.curve()).collect()
    }

    pub(crate) fn claims(self) -> Vec<Claim> {
        let Self {
            object,
            place,
            change,
            holders,
            leans,
        } = self;
        let own = |part| Unit {
            object,
            place,
            part,
        };
        let mut found: Vec<(Unit, Hold)> = Vec::new();
        match change {
            ObjectChange::Created => found.push((own(Part::Whole), Hold::Creates)),
            ObjectChange::Removed => found.push((own(Part::Whole), Hold::Writes)),
            ObjectChange::Changed(properties) => {
                let chosen = properties.into_iter().filter(|own| !is_fact(object, *own));
                for property in chosen {
                    let (written, leaned) = parts_of(object, property);
                    found.extend(written.map(|part| (own(part), Hold::Writes)));
                    found.extend(leaned.map(|part| (own(part), Hold::LeansOn)));
                }
            }
        }
        found.extend(leans.into_iter().map(|unit| (unit, Hold::LeansOn)));
        found.sort_unstable();
        found.dedup();
        let claims = found.into_iter().map(|(unit, hold)| Claim {
            unit,
            hold,
            // Хозяева соседа, на которого опираются, здесь неизвестны: их назовёт тот, кто станет его менять.
            holders: if unit.object == object {
                holders.clone()
            } else {
                Vec::new()
            },
        });
        claims.collect()
    }
}

/// Не выбор, а то, что нашли в файле. Переписали файл — и эти свойства другие у всех, кто бы что ни правил: спорить о них не с кем, а сводит их
/// [`MediaLibrary::merged`](super::media::MediaLibrary::merged).
fn is_fact(object: DocumentObject, property: Property) -> bool {
    const FACTS: [&str; 4] = ["streams", "duration", "frame_size", "frame_rate"];
    let is_of_file = matches!(property, Property::Field(field) if FACTS.contains(&field));
    matches!(object, DocumentObject::Media(_)) && is_of_file
}

/// Место клипа: дорожка, края, начало материала и скорость. Соседний переход стоит на нём же.
pub(crate) const CLIP_PLACE: &str = "place";
/// Все постоянные значения эффекта: по одному они не значат того, что вместе.
const EFFECT_SETTINGS: &str = "settings";

/// Строка титра, её отрезки и времена её слов: меняются они вместе.
pub(crate) const TEXT_LETTERS: &str = "text.letters";
/// От чего отсчитаны ключи клипа: его левый край и ход по материалу. Обрезка начала и скорость это меняют, а ключ, где бы на
/// клипе он ни стоял, на это опирается.
pub(crate) const CLOCK: &str = "clock";
/// Связь с клипами того же материала.
pub(crate) const LINK: &str = "link";
/// Длина содержимого графики: по ней тянутся копии.
pub(crate) const LENGTH: &str = "length";
/// Чем нарисована фигура и что за частицы: ручки у каждого вида свои.
const SHAPE_KIND: &str = "kind";
const PARTICLES_KIND: &str = "preset";
/// Повторён ли клип вообще: на этом стоят и ручки копий, и их зоны.
pub(crate) const COPIES: &str = "copies";
/// Какой вид графики первый и есть ли у неё виды вообще: остальные помнят отличия от первого.
pub(crate) const LOOKS: &str = "looks";

/// Поля клипа, которые меняют порознь. Остальное — спор о клипе целиком.
const CLIP_PARTS: [&str; 42] = [
    "name",
    "speed_rendering",
    "enabled",
    "fades",
    "motions",
    "ends",
    "blur",
    "voice_care",
    "follow",
    "belonging",
    "beside",
    "matte",
    "physics",
    "repaint",
    "outside",
    "steadiness",
    "blend",
    "stabilize",
    "denoise",
    "detail",
    "auto_reframe",
    COPIES,
    "guide",
    // Точка вращения. Чтобы картинка при этом не сдвинулась, правке бывает нужно и место: тогда названо и оно.
    "pivot",
    LINK,
    CLOCK,
    "effects",
    "masks",
    "silhouette",
    // Своё в других форматах кадра.
    "fit",
    "room",
    "is_shown",
    // Фигура и частицы.
    SHAPE_KIND,
    "ties",
    "wraps",
    PARTICLES_KIND,
    "source",
    "picture",
    "lands_on",
    "behind",
    // Чем клип звучит и что играет.
    INSTRUMENT,
    PLAYS,
];

/// Части объектов этого вида, у которых есть своё имя, кроме ручек и ключей. Пусто — о таком объекте спорят целиком.
pub fn named_parts(object: DocumentObject) -> Vec<&'static str> {
    use DocumentObject as Object;
    match object {
        Object::Clip(_) => {
            let dress = TextParameter::ALL.map(TextParameter::field);
            // Эти двое ни одной ручкой не ведутся.
            let dress = dress.into_iter().chain(["text.font", "text.alignment"]);
            let mut parts: Vec<_> = CLIP_PARTS.into_iter().chain(dress).collect();
            parts.extend([CLIP_PLACE, TEXT_LETTERS, PARTS]);
            parts.sort_unstable();
            parts.dedup();
            parts
        }
        Object::Effect(_) => [EFFECT_PARTS, &[EFFECT_SETTINGS]].concat(),
        Object::Track(_) => TRACK_PARTS.to_vec(),
        Object::Marker(_) => MARKER_PARTS.to_vec(),
        Object::Media(_) => MEDIA_PARTS.to_vec(),
        Object::Compound(_) => COMPOUND_PARTS.to_vec(),
        Object::Look { .. } => LOOK_PARTS.to_vec(),
        Object::Instrument(_) => INSTRUMENT_PARTS.to_vec(),
        Object::Pattern(_) => PATTERN_PARTS.to_vec(),
        Object::Project => PROJECT_PARTS.to_vec(),
        _ => Vec::new(),
    }
}

const EFFECT_PARTS: &[&str] = &["enabled", "name", "head_start", "masks", "folder"];
const TRACK_PARTS: &[&str] = &[
    "name",
    "visible",
    "locked",
    "muted",
    "effects",
    "mix.volume",
    "mix.balance",
    "mix.solo",
    "mix.role",
    "mix.ducking",
];
/// Положение, а отдельно от него подпись.
const MARKER_PARTS: &[&str] = &["at", "name"];
const MEDIA_PARTS: &[&str] = &["name", "effects"];
const COMPOUND_PARTS: &[&str] = &["name", "outside", "ends", LOOKS, "template", LENGTH];
const LOOK_PARTS: &[&str] = &["name"];
const INSTRUMENT_PARTS: &[&str] = &["name", INSTRUMENT_KIND, "state", "output"];
/// О нотах спорят по одной: каждая — свой объект.
const PATTERN_PARTS: &[&str] = &["name", "length"];
/// Настройки проекта, правки речи, музыка и то, что относится ко всем форматам сразу.
const PROJECT_PARTS: &[&str] = &[
    "frame_size",
    "frame_rate",
    "sample_rate",
    "channels",
    "master",
    "ceiling",
    "keep_ends",
    "blurs_motion",
    "shutter_angle",
    "blur_samples",
    "speech_fixes",
    "main_zone",
    "formats",
    TEMPO,
    METER,
    KEY,
];

/// Какие части меняет свойство и на какие опирается.
fn parts_of(
    object: DocumentObject,
    property: Property,
) -> (impl Iterator<Item = Part>, impl Iterator<Item = Part>) {
    let part = part_of(object, property);
    let mut also = None;
    let mut leaned = Vec::new();
    match (object, property) {
        (DocumentObject::Effect(_), Property::Knob(knob)) => also = Some(Part::Knob("", knob)),
        // Ручки у каждого инструмента свои.
        (DocumentObject::Instrument(_), Property::Knob(_)) => {
            leaned.push(Part::Named(INSTRUMENT_KIND));
        }
        // Отрезки спорят и со строкой, и с общим оформлением: оно видно там, где у отрезков нет своего.
        (_, Property::Field(PARTS)) => also = Some(Part::Named(PARTS)),
        (_, Property::Field(field)) if is_common_dress(field) => leaned.push(Part::Named(PARTS)),
        (_, Property::Field("guide")) => leaned.push(Part::Named(COPIES)),
        (_, Property::PartKnob(of, _) | Property::PartKeys(of, _) | Property::Key(of, ..)) => {
            leaned.extend(match of {
                COPIES => Some(Part::Named(COPIES)),
                INSTRUMENT => Some(Part::Named(INSTRUMENT)),
                "shape" => Some(Part::Named(SHAPE_KIND)),
                "particles" => Some(Part::Named(PARTICLES_KIND)),
                TEXT => Some(Part::Named(PARTS)),
                _ => None,
            });
        }
        _ => {}
    }
    if let Property::Key(of, knob, _) = property {
        // Ключ держится за то, что кривая вообще есть и ведёт её он.
        leaned.push(curve_of(object, of, knob));
    }
    (std::iter::once(part).chain(also), leaned.into_iter())
}

fn is_common_dress(field: &str) -> bool {
    field.starts_with("text.") && ![LETTERS, PARTS, WORDS, KIND].contains(&field)
}

/// Часть, которой принадлежит свойство объекта. Чего здесь не названо, о том спорят вместе со всем объектом.
fn part_of(object: DocumentObject, property: Property) -> Part {
    use DocumentObject as Object;
    let named = |known: &[&'static str], field: &'static str| {
        if known.contains(&field) {
            Part::Named(field)
        } else {
            Part::Whole
        }
    };
    match (object, property) {
        (Object::Clip(_), property) => part_of_clip(property),
        (_, Property::Key(of, knob, at)) => Part::Key(of, knob, at),
        // Тип эффекта, его схема и значения согласованы между собой, а кривая каждой ручки — своя.
        (Object::Effect(_), Property::Knob(_)) => Part::Named(EFFECT_SETTINGS),
        (Object::Effect(_), Property::Keys(knob)) => Part::Knob("", knob),
        (Object::Effect(_), Property::Field(field)) => named(EFFECT_PARTS, field),
        (Object::Track(_), Property::Field(field)) => named(TRACK_PARTS, field),
        (Object::Marker(_), Property::Field(field)) => named(MARKER_PARTS, field),
        (Object::Media(_), Property::Field(field)) => named(MEDIA_PARTS, field),
        (Object::Compound(_), Property::Field(field)) => named(COMPOUND_PARTS, field),
        (Object::Look { .. }, Property::Field(field)) => named(LOOK_PARTS, field),
        (Object::Instrument(_), Property::Field(field)) => named(INSTRUMENT_PARTS, field),
        (Object::Instrument(_), Property::Knob(knob)) => Part::Knob("", knob),
        (Object::Pattern(_), Property::Field(field)) => named(PATTERN_PARTS, field),
        // Настройки проекта ни в каком объекте не лежат, и каждая сама по себе.
        (Object::Project, Property::Field(field)) => Part::Named(field),
        (Object::Project, Property::Knob(knob)) => Part::Knob("", knob),
        // Ручки булавок, зон и сил лежат у клипа под именем его части.
        (
            Object::Pin { .. } | Object::Zone { .. } | Object::Force { .. },
            Property::Knob(knob)
            | Property::PartKnob(_, knob)
            | Property::Keys(knob)
            | Property::PartKeys(_, knob),
        ) => Part::Knob("", knob),
        _ => Part::Whole,
    }
}

fn part_of_clip(property: Property) -> Part {
    match property {
        Property::Field(
            "track" | "stream" | "timeline" | "source_start" | "speed" | "motion"
            | "content_length"
            // Ключи частиц, оставшиеся в отрезанном начале.
            | "past",
        ) => Part::Named(CLIP_PLACE),
        // Контуры фигуры и рисунок, из которого она пришла, — это и есть её вид.
        Property::Field("outlines" | "origin") => Part::Named(SHAPE_KIND),
        Property::Field(LETTERS | PARTS | WORDS | KIND) => Part::Named(TEXT_LETTERS),
        // Ось без своей кривой и путь на обе оси — одна ручка места.
        Property::Field("path" | "separate_axes") => clip_curve("", knobs::POSITION.id()),
        Property::Field("uniform_scale") => clip_curve("", scale()),
        Property::Field(field) if CLIP_PARTS.contains(&field) || is_common_dress(field) => {
            Part::Named(field)
        }
        // Материал у клипа другой или поменялось то, чему имени здесь не дали.
        Property::Field(_) => Part::Whole,
        Property::Knob(knob) | Property::Keys(knob) => clip_curve("", knob),
        Property::PartKnob(of, knob) | Property::PartKeys(of, knob) => clip_curve(of, knob),
        Property::Key(of, knob, at) => match clip_curve(of, knob) {
            Part::Knob(of, knob) => Part::Key(of, knob, at),
            _ => Part::Key(of, knob, at),
        },
    }
}

fn curve_of(object: DocumentObject, of: &'static str, knob: Id) -> Part {
    match object {
        DocumentObject::Clip(_) => clip_curve(of, knob),
        _ => Part::Knob("", knob),
    }
}

/// Ручка вместе с теми, без которых она не значит ничего: обе оси места, обе оси размера, все края подрезки.
fn clip_curve(of: &'static str, knob: Id) -> Part {
    use crate::model::keyframe::StyleParameter as Style;
    if of == TEXT {
        let parameter = TextParameter::from_id(knob);
        return parameter.map_or(Part::Knob(of, knob), |parameter| {
            Part::Named(parameter.field())
        });
    }
    if !of.is_empty() {
        return Part::Knob(of, knob);
    }
    let known = Style::ALL.into_iter();
    let mut known = known.filter(|style| style.described().knob().id() == knob);
    Part::Knob(
        of,
        match known.next() {
            Some(Style::PositionX | Style::PositionY) => knobs::POSITION.id(),
            Some(Style::Scale | Style::ScaleY) => scale(),
            Some(Style::CropLeft | Style::CropRight | Style::CropTop | Style::CropBottom) => {
                Style::CropLeft.described().knob().id()
            }
            _ => knob,
        },
    )
}

fn scale() -> Id {
    crate::model::keyframe::StyleParameter::Scale
        .described()
        .knob()
        .id()
}

/// Всё, что заняла одна правка.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Claims(Vec<Claim>);

impl Claims {
    pub(crate) fn of(written: impl IntoIterator<Item = Written>) -> Self {
        Self(written.into_iter().flat_map(Written::claims).collect())
    }

    /// Прочитанное, но не тронутое.
    pub(crate) fn reading(units: impl IntoIterator<Item = Unit>) -> Self {
        Self(units.into_iter().map(Claim::reading).collect())
    }

    pub fn iter(&self) -> impl Iterator<Item = &Claim> {
        self.0.iter()
    }

    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Свои части, о которых есть спор с `others`, вместе с чужой частью, из-за которой он вышел.
    pub fn disputed_by<'a>(&'a self, others: &'a Self) -> Vec<(&'a Claim, &'a Claim)> {
        self.disputed_with(&others.by_object())
    }

    /// То же, когда чужое уже разложено по объектам: с ним сверяют много правок подряд.
    pub(crate) fn disputed_with<'a>(
        &'a self,
        others: &ByObject<'a>,
    ) -> Vec<(&'a Claim, &'a Claim)> {
        let own = self.0.iter();
        let disputed = own.filter_map(|own| Some((own, others.meeting(own)?)));
        disputed.collect()
    }

    pub(crate) fn by_object(&self) -> ByObject<'_> {
        let mut index = ByObject::default();
        for claim in &self.0 {
            let own = index.own.entry(claim.unit.object);
            own.or_default().push(claim);
            for holder in &claim.holders {
                index.held.entry(*holder).or_default().push(claim);
            }
        }
        index
    }
}

/// Занятые части по объектам: правка тысячи клипов не сверяется с тысячей чужих попарно.
#[derive(Debug, Default)]
pub(crate) struct ByObject<'a> {
    own: HashMap<DocumentObject, Vec<&'a Claim>>,
    /// Те, кто на объекте держится.
    held: HashMap<DocumentObject, Vec<&'a Claim>>,
}

impl<'a> ByObject<'a> {
    /// Чужая часть, с которой спорит `own`: у того же объекта, у его хозяев или у того, что он держит.
    fn meeting(&self, own: &Claim) -> Option<&'a Claim> {
        let object = &own.unit.object;
        let near = std::iter::once(object).chain(&own.holders);
        let near = near.filter_map(|object| self.own.get(object));
        let mut near = near.chain(self.held.get(object)).flatten().copied();
        near.find(|other| own.disputes(other))
    }
}
