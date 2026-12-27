//! Графика: ручки, которые она показывает снаружи, семья клипов, субтитры и шаблоны.
use super::{
    Around, Inner, Wire,
    amounts::{Area, Pixels},
    clips::LinkPolicy,
    field,
    fragment::Json,
    ids::{ClipRef, Key, MediaRef},
    is_default,
    keys::KnobRef,
    knobs::KnobValue,
    look::{Look, LookEdits},
    mirror,
    motions::{MotionEdit, MotionKind},
    shapes::Print,
    text::{TextEdit, TextKind, TextStyle, WordTime},
    time::{Moment, Span},
};
use crate::{fault::Fault, reasons, refusals, report::object_name};
use document::{
    model::{
        clip_style::ClipStyle,
        ids::CompoundId,
        motion::{MotionKind as ModelMotion, Subject},
        outside::{OutsideValue as ModelValue, OutsideWhat as ModelWhat, Socket as ModelSocket},
        project::{
            Caption as ModelCaption, CaptionDress as ModelDress, Project, TemplateMark as ModelMark,
        },
        text::{TextPresentation, WordTimes},
    },
    project_file::{ProjectRecord, Renumbering, decode, decode_renumbered, encode},
};
use property::Id;
use protocol::{ObjectId, RefusalCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Что именно вынесено у клипа внутри графики.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum OutsideWhat {
    /// Текст титра.
    Words,
    /// Картинка: другой файл на том же месте.
    Picture,
    /// Любая ручка.
    Knob(KnobRef),
}

impl Wire for OutsideWhat {
    type Model = ModelWhat;

    fn read(self, around: &Around<'_>) -> Result<ModelWhat, Fault> {
        Ok(match self {
            Self::Words => ModelWhat::Words,
            Self::Picture => ModelWhat::Picture,
            Self::Knob(knob) => ModelWhat::Knob(field!(around, knob, "knob")),
        })
    }

    fn write(model: &ModelWhat) -> Self {
        match model {
            ModelWhat::Words => Self::Words,
            ModelWhat::Picture => Self::Picture,
            ModelWhat::Knob(knob) => Self::Knob(KnobRef::write(knob)),
        }
    }
}

mirror! {
    /// Место внутри графики, куда ложится значение.
    struct Socket = ModelSocket {
        /// Клип внутри графики.
        clip: Inner<ClipRef>,
        what: Inner<OutsideWhat>,
    }
}

/// Чем занята вынесенная ручка: текстом, картинкой или обычным значением.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum OutsideValue {
    Words(#[schemars(extend("x-content" = true))] String),
    Picture(MediaRef),
    Knob(KnobValue),
}

impl Wire for OutsideValue {
    type Model = ModelValue;

    fn read(self, around: &Around<'_>) -> Result<ModelValue, Fault> {
        Ok(match self {
            Self::Words(words) => ModelValue::Words(words),
            Self::Picture(media) => ModelValue::Picture(field!(around, media, "picture")),
            Self::Knob(value) => ModelValue::Knob(field!(around, value, "knob")),
        })
    }

    fn write(model: &ModelValue) -> Self {
        match model {
            ModelValue::Words(words) => Self::Words(words.clone()),
            ModelValue::Picture(media) => Self::Picture(MediaRef::write(media)),
            ModelValue::Knob(value) => Self::Knob(KnobValue::write(value)),
        }
    }
}

/// Значения вынесенных ручек по их именам.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(extend("x-knobs" = true))]
pub struct OutsideValues(pub BTreeMap<Key, OutsideValue>);

impl Wire for OutsideValues {
    type Model = Vec<(Id, ModelValue)>;

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        let read = |(name, value): (Key, OutsideValue)| {
            let entry = name.clone().read(around);
            let entry = entry.and_then(|own| Ok((own, value.read(around)?)));
            entry.map_err(|fault| fault.inside(&name.0))
        };
        self.0.into_iter().map(read).collect()
    }

    /// Из двух значений одной ручки действует последнее — оно и останется.
    fn write(model: &Self::Model) -> Self {
        let entries = model.iter();
        Self(
            entries
                .map(|(name, value)| (Key::write(name), OutsideValue::write(value)))
                .collect(),
        )
    }
}

mirror! {
    /// С какой стороны соседа стоит клип.
    enum Side = document::model::beside::Side { Below, Above, RightOf, LeftOf }
}

mirror! {
    /// За кем стоит клип: его место отсчитано от края соседа.
    struct Beside = document::model::beside::Beside {
        /// Сосед; разрезанный — всеми своими кусками.
        pieces: Vec<ClipRef>,
        side: Side,
        /// Просвет. Отрицательный — внахлёст.
        gap: Pixels,
    }
}

mirror! {
    /// Как выстроить клипы.
    enum LineUp = document::model::project::LineUp {
        /// Слева направо.
        Row,
        /// Сверху вниз.
        Column,
    }
}

mirror! {
    /// Что в чужой картинке считать «есть».
    enum MatteReading = document::model::matte::MatteReading {
        /// Её непрозрачность.
        Shape,
        /// Её яркость.
        Brightness,
    }
}

mirror! {
    /// Чьей картинкой вырезать клип.
    struct Matte = document::model::matte::Matte {
        /// Клип-маска; разрезанный — всеми своими кусками.
        pieces: Vec<ClipRef>,
        reading: MatteReading,
        /// Видно, наоборот, всё, кроме маски.
        #[serde(default, skip_serializing_if = "is_default")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        is_inverted: bool,
        /// Показывать ли саму маску.
        #[serde(default, skip_serializing_if = "is_default")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        shows_source: bool,
    }
}

mirror! {
    /// Рамка плашки до правки того, что она облегает, и после: и ту и другую меряет движок.
    struct FittedFrames = document::model::project::FittedFrames {
        before: Area,
        after: Area,
    }
}

mirror! {
    /// Место перехода: склейка или свободный край клипа.
    enum Joint = document::model::creative::Joint {
        /// На склейке двух соседних клипов; середина перехода — ровно на ней.
        Cut { outgoing: ClipRef, incoming: ClipRef },
        /// В начале клипа: он появляется из пустоты.
        Entrance(clip: ClipRef),
        /// В конце клипа: он уходит в пустоту.
        Exit(clip: ClipRef),
    }
}

mirror! {
    /// Что делать, если файл уже стоит на таймлайне.
    #[derive(Copy, Default)]
    enum MediaRemovalPolicy = document::model::media::MediaRemovalPolicy {
        /// Отказать.
        #[default]
        RefuseWhenInUse,
    }
}

/// Подпись, которую ещё не поставили на монтаж.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["text.range_wrong"]))]
pub struct Caption {
    pub text: String,
    pub timeline: Span,
    /// Когда звучит каждое слово, от начала подписи. Не названы — слова сразу все.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<WordTime>,
}

impl Wire for Caption {
    type Model = ModelCaption;

    fn read(self, around: &Around<'_>) -> Result<ModelCaption, Fault> {
        let words = field!(around, self.words, "words");
        let wrong = || Fault::new(reasons::TEXT_RANGE_WRONG).inside("words");
        Ok(ModelCaption {
            timeline: field!(around, self.timeline, "timeline"),
            words: WordTimes::restore(words, &self.text).ok_or_else(wrong)?,
            text: self.text,
        })
    }

    fn write(model: &ModelCaption) -> Self {
        let ModelCaption {
            text,
            timeline,
            words,
        } = model;
        Self {
            text: text.clone(),
            timeline: Span::write(timeline),
            words: words.as_slice().iter().map(WordTime::write).collect(),
        }
    }
}

/// Общий вид всех субтитров. Ключи и времена слов у каждого свои, поэтому здесь их нет.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct CaptionDress {
    pub style: TextStyle,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub motions: Vec<MotionKind>,
    /// Место на кадре, размер и прозрачность.
    pub look: Look,
}

impl Wire for CaptionDress {
    type Model = ModelDress;

    fn read(self, around: &Around<'_>) -> Result<ModelDress, Fault> {
        let kind = TextKind::AutomaticSubtitle.read(around)?;
        let style = self.style.read_as(kind, around);
        let style = style.map_err(|fault| fault.inside("style"))?;
        let place: ClipStyle = field!(around, self.look, "look");
        let motions: Vec<ModelMotion> = field!(around, self.motions, "motions");
        let mut each = motions.iter();
        if let Some(strange) = each.position(|motion| !motion.is_fit_for(Subject::Letters)) {
            let rejected = Fault::with_code(RefusalCode::NotAllowedHere, reasons::MOTION_REJECTED);
            return Err(rejected.at_item(strange).inside("motions"));
        }
        Ok(ModelDress {
            text: TextPresentation::new(kind, style),
            motions,
            place,
        })
    }

    fn write(model: &ModelDress) -> Self {
        let ModelDress {
            text,
            motions,
            place,
        } = model;
        Self {
            style: TextStyle::write(text.style()),
            motions: Wire::write(motions),
            look: Look::write(place),
        }
    }
}

mirror! {
    /// Правка вида, общая для всех субтитров из речи.
    enum CaptionEdit = document::model::project::CaptionEdit {
        Text(edit: TextEdit),
        /// Движения клипа `sample` правятся, и остальные получают такие же.
        Motion { sample: ClipRef, edit: MotionEdit },
        /// Названные свойства вида.
        Style(look: LookEdits),
    }
}

mirror! {
    /// Из какого шаблона пришла графика.
    struct TemplateMark = ModelMark {
        /// Номер шаблона: он один у всех его изданий, как бы ни звали файл.
        key: Print,
        /// Издание: другое содержимое — другое число.
        edition: Print,
    }
}

mirror! {
    /// Куда и как вливают шаблон.
    enum Delivery = document::model::project::Delivery {
        /// Поставить клип в открытый монтаж.
        Place {
            at: Moment,
            #[serde(default)]
            links: LinkPolicy,
        },
        /// Заменить содержимое графики, которая в проекте уже есть.
        Renew,
        /// Показать графику из шаблона в этом клипе: у остальных копий остаётся прежняя.
        Swap { clip: ClipRef },
    }
}

/// Шаблон: запись проекта, в которой лежит одна графика и всё, что ей нужно.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["record.broken", "record.too_new"]))]
pub struct Parcel {
    pub file: Json,
    /// Номера уже выданы этим проектом и не пересекаются с его объектами. Обычно это не так, и номера назначит сама
    /// программа.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub is_numbered: bool,
}

/// Файл, который в проекте уже есть, остаётся одним и тем же файлом.
fn numbers_for(project: &Project, parcel: &Project, renewed: Option<CompoundId>) -> Renumbering {
    let own = parcel.parcel_subject().zip(renewed);
    let own = own.map(|(theirs, ours)| (theirs.value(), ours.value()));
    let same_files = parcel.media_sources().iter().filter_map(|theirs| {
        let path = theirs.asset_path()?;
        let mut ours = project.media_sources().iter();
        let ours = ours.find(|ours| ours.asset_path() == Some(path))?;
        Some((theirs.id().value(), ours.id().value()))
    });
    Renumbering {
        shift: project.free_number(),
        known: own.into_iter().chain(same_files).collect(),
    }
}

/// Объект записи, чей номер проекту уже знаком. Своими записи вправе звать только графику, которую она обновляет, и
/// файлы, которые в проекте уже лежат: остальные номера выдаёт проект.
fn taken_number(
    project: &Project,
    parcel: &Project,
    renewed: Option<CompoundId>,
) -> Option<ObjectId> {
    let own = numbers_for(project, parcel, renewed).known;
    let clips = parcel.clips_everywhere();
    let motions = clips.flat_map(|clip| clip.motions().as_slice());
    let motions = motions.map(|motion| ObjectId::Motion(motion.id().value()));
    let nothing = Project::new(parcel.settings());
    let listed = parcel.touched_since(&nothing).into_iter();
    let listed = listed.map(|touched| object_name(touched.object));
    listed.chain(motions).find(|object| {
        let number = match object {
            ObjectId::Media(number) | ObjectId::Compound(number) => {
                if own.get(number) == Some(number) {
                    return false;
                }
                *number
            }
            ObjectId::Track(number)
            | ObjectId::Clip(number)
            | ObjectId::Effect(number)
            | ObjectId::Mask(number)
            | ObjectId::Motion(number)
            | ObjectId::Transition(number)
            | ObjectId::Marker(number)
            | ObjectId::Table(number)
            | ObjectId::TrackedObject(number) => *number,
            _ => return false,
        };
        number < project.free_number()
    })
}

/// Шаблон графики вместе с отметкой, по которой его узнают в проекте.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub parcel: Parcel,
    pub mark: TemplateMark,
}

impl Wire for Template {
    type Model = (Box<Project>, ModelMark);

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        let mark = field!(around, self.mark, "mark");
        let parcel = self.parcel.numbered(mark, around);
        let parcel = parcel.map_err(|fault| fault.inside("file").inside("parcel"))?;
        Ok((Box::new(parcel), mark))
    }

    fn write((parcel, mark): &Self::Model) -> Self {
        let file = Json::of(encode(ProjectRecord::excerpt(parcel)));
        Self {
            parcel: Parcel {
                file,
                is_numbered: true,
            },
            mark: TemplateMark::write(mark),
        }
    }
}

impl Parcel {
    /// Графику, которая в проекте уже есть, узнают по отметке: её номера остаются прежними.
    fn numbered(self, mark: ModelMark, around: &Around<'_>) -> Result<Project, Fault> {
        let bytes = self.file.bytes();
        let broken = |error| refusals::fault_of_load(&error);
        let parcel = decode(&bytes).map_err(broken)?;
        let mut compounds = around.project.compounds().iter();
        let known = compounds.find(|compound| {
            let own = compound.template();
            own.is_some_and(|own| own.key == mark.key)
        });
        let known = known.map(|compound| compound.id());
        if self.is_numbered {
            return match taken_number(around.project, &parcel, known) {
                Some(taken) => Err(Fault::new(reasons::RECORD_BROKEN)
                    .with("what", "repeated_number")
                    .about(taken)),
                None => Ok(parcel),
            };
        }
        let numbers = numbers_for(around.project, &parcel, known);
        decode_renumbered(&bytes, numbers).map_err(broken)
    }
}
