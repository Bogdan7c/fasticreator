//! Имя объекта документа: вид и номер одной строкой.
use super::{FormatId, LookId};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, fmt, str::FromStr};

/// Вид объекта документа.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ObjectKind {
    /// Сам проект: его настройки и то, что ни одному объекту не принадлежит.
    Project,
    /// Файл библиотеки.
    Media,
    Track,
    Clip,
    Effect,
    EffectFolder,
    /// Правка, общая для нескольких клипов.
    SharedEffect,
    Mask,
    /// Движение клипа: появление, уход или то, что идёт всё время.
    Motion,
    Transition,
    Marker,
    /// Составной клип или графика: монтаж внутри монтажа.
    Compound,
    /// Вид графики.
    Look,
    /// Формат кадра.
    Format,
    Table,
    /// Предмет, найденный слежением.
    TrackedObject,
    LinkGroup,
    /// Булавка на картинке клипа.
    Pin,
    /// Зона копий клипа.
    Zone,
    /// Сила, которая действует на частицы клипа.
    Force,
    /// Инструмент проекта.
    Instrument,
    /// Паттерн с нотами.
    Pattern,
    /// Нота паттерна.
    Note,
}

impl ObjectKind {
    pub const ALL: &'static [Self] = &[
        Self::Project,
        Self::Media,
        Self::Track,
        Self::Clip,
        Self::Effect,
        Self::EffectFolder,
        Self::SharedEffect,
        Self::Mask,
        Self::Motion,
        Self::Transition,
        Self::Marker,
        Self::Compound,
        Self::Look,
        Self::Format,
        Self::Table,
        Self::TrackedObject,
        Self::LinkGroup,
        Self::Pin,
        Self::Zone,
        Self::Force,
        Self::Instrument,
        Self::Pattern,
        Self::Note,
    ];

    /// Слово, с которого начинается имя такого объекта.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Media => "media",
            Self::Track => "track",
            Self::Clip => "clip",
            Self::Effect => "effect",
            Self::EffectFolder => "effect_folder",
            Self::SharedEffect => "shared_effect",
            Self::Mask => "mask",
            Self::Motion => "motion",
            Self::Transition => "transition",
            Self::Marker => "marker",
            Self::Compound => "compound",
            Self::Look => "look",
            Self::Format => "format",
            Self::Table => "table",
            Self::TrackedObject => "tracked_object",
            Self::LinkGroup => "link_group",
            Self::Pin => "pin",
            Self::Zone => "zone",
            Self::Force => "force",
            Self::Instrument => "instrument",
            Self::Pattern => "pattern",
            Self::Note => "note",
        }
    }

    /// Как выглядит имя после слова и двоеточия: регулярное выражение для схемы.
    const fn rest(self) -> &'static str {
        match self {
            Self::Project => "",
            Self::Look => ":[0-9]+/[a-z][a-z0-9_-]*",
            Self::Format => ":[a-z][a-z0-9_-]*",
            Self::Pin | Self::Zone | Self::Force => ":[0-9]+/[0-9]+",
            _ => ":[0-9]+",
        }
    }

    /// Регулярное выражение имени объекта этого вида.
    pub fn pattern(self) -> String {
        format!("^{}{}$", self.word(), self.rest())
    }
}

/// Объект документа. Номер не достаётся другому ни после отмены, ни после открытия файла.
///
/// На проводе это строка: «clip:12», «look:5/look-2», «format:format-1», «pin:12/3». Она одинакова в ответах, событиях и
/// входе команд, поэтому полученное имя можно вставить в следующую команду как есть.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[non_exhaustive]
pub enum ObjectId {
    Project,
    Media(u64),
    Track(u64),
    Clip(u64),
    Effect(u64),
    EffectFolder(u64),
    SharedEffect(u64),
    Mask(u64),
    Motion(u64),
    Transition(u64),
    Marker(u64),
    Compound(u64),
    Look {
        compound: u64,
        look: LookId,
    },
    Format(FormatId),
    Table(u64),
    TrackedObject(u64),
    LinkGroup(u64),
    // У половин разрезанного клипа номера булавок, зон и сил одни и те же, поэтому клип — часть имени.
    Pin {
        clip: u64,
        pin: u64,
    },
    Zone {
        clip: u64,
        zone: u64,
    },
    Force {
        clip: u64,
        force: u64,
    },
    Instrument(u64),
    Pattern(u64),
    Note(u64),
    /// То, что создала бы правка, если её подтвердить: «clip:new-2». Настоящего номера у него ещё нет, и называть его
    /// нельзя: тот достался бы другому. Имя действует внутри одного ответа и внутри своего жеста, в командах — нет.
    New {
        kind: ObjectKind,
        which: u64,
        /// Вид графики, булавка, зона или сила того, чего ещё нет: «pin:new-2/3». У остального пусто.
        inside: Option<String>,
    },
}

/// Между видом и счётом у того, чего ещё нет.
const NEW: &str = "new-";

impl ObjectId {
    pub const fn kind(&self) -> ObjectKind {
        match self {
            Self::Project => ObjectKind::Project,
            Self::Media(_) => ObjectKind::Media,
            Self::Track(_) => ObjectKind::Track,
            Self::Clip(_) => ObjectKind::Clip,
            Self::Effect(_) => ObjectKind::Effect,
            Self::EffectFolder(_) => ObjectKind::EffectFolder,
            Self::SharedEffect(_) => ObjectKind::SharedEffect,
            Self::Mask(_) => ObjectKind::Mask,
            Self::Motion(_) => ObjectKind::Motion,
            Self::Transition(_) => ObjectKind::Transition,
            Self::Marker(_) => ObjectKind::Marker,
            Self::Compound(_) => ObjectKind::Compound,
            Self::Look { .. } => ObjectKind::Look,
            Self::Format(_) => ObjectKind::Format,
            Self::Table(_) => ObjectKind::Table,
            Self::TrackedObject(_) => ObjectKind::TrackedObject,
            Self::LinkGroup(_) => ObjectKind::LinkGroup,
            Self::Pin { .. } => ObjectKind::Pin,
            Self::Zone { .. } => ObjectKind::Zone,
            Self::Force { .. } => ObjectKind::Force,
            Self::Instrument(_) => ObjectKind::Instrument,
            Self::Pattern(_) => ObjectKind::Pattern,
            Self::Note(_) => ObjectKind::Note,
            Self::New { kind, .. } => *kind,
        }
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let word = self.kind().word();
        match self {
            Self::Project => out.write_str(word),
            Self::Media(id)
            | Self::Track(id)
            | Self::Clip(id)
            | Self::Effect(id)
            | Self::EffectFolder(id)
            | Self::SharedEffect(id)
            | Self::Mask(id)
            | Self::Motion(id)
            | Self::Transition(id)
            | Self::Marker(id)
            | Self::Compound(id)
            | Self::Table(id)
            | Self::TrackedObject(id)
            | Self::LinkGroup(id)
            | Self::Instrument(id)
            | Self::Pattern(id)
            | Self::Note(id) => write!(out, "{word}:{id}"),
            Self::Look { compound, look } => write!(out, "{word}:{compound}/{look}"),
            Self::Format(format) => write!(out, "{word}:{format}"),
            Self::Pin { clip, pin: part }
            | Self::Zone { clip, zone: part }
            | Self::Force { clip, force: part } => write!(out, "{word}:{clip}/{part}"),
            Self::New { which, inside, .. } => match inside {
                Some(inside) => write!(out, "{word}:{NEW}{which}/{inside}"),
                None => write!(out, "{word}:{NEW}{which}"),
            },
        }
    }
}

impl From<ObjectId> for String {
    fn from(object: ObjectId) -> Self {
        object.to_string()
    }
}

/// Строка, которая ни одного объекта назвать не может.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadObjectId;

impl fmt::Display for BadObjectId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("expected an object name like clip:12")
    }
}

impl std::error::Error for BadObjectId {}

impl TryFrom<String> for ObjectId {
    type Error = BadObjectId;

    fn try_from(text: String) -> Result<Self, BadObjectId> {
        text.parse()
    }
}

/// Номер без знака и ведущих нулей: у одного объекта одно написание.
fn number(text: &str) -> Result<u64, BadObjectId> {
    let number: u64 = text.parse().map_err(|_| BadObjectId)?;
    (number.to_string() == text)
        .then_some(number)
        .ok_or(BadObjectId)
}

/// Имя того, чего ещё нет. Виды и форматы зовутся ключами, а не номерами, поэтому у формата такого имени не бывает.
fn unborn(kind: ObjectKind, rest: &str) -> Result<ObjectId, BadObjectId> {
    let (which, inside) = match rest.split_once('/') {
        Some((which, inside)) => (which, Some(inside)),
        None => (rest, None),
    };
    let is_right = match (kind, inside) {
        (ObjectKind::Project | ObjectKind::Format, _) => false,
        (ObjectKind::Look, Some(look)) => LookId::new(look).is_ok(),
        (ObjectKind::Pin | ObjectKind::Zone | ObjectKind::Force, Some(mark)) => {
            number(mark).is_ok()
        }
        (ObjectKind::Look | ObjectKind::Pin | ObjectKind::Zone | ObjectKind::Force, None) => false,
        (_, inside) => inside.is_none(),
    };
    let which = number(which)?;
    is_right
        .then_some(ObjectId::New {
            kind,
            which,
            inside: inside.map(str::to_owned),
        })
        .ok_or(BadObjectId)
}

impl FromStr for ObjectId {
    type Err = BadObjectId;

    fn from_str(text: &str) -> Result<Self, BadObjectId> {
        if text == ObjectKind::Project.word() {
            return Ok(Self::Project);
        }
        let (word, rest) = text.split_once(':').ok_or(BadObjectId)?;
        let mut kinds = ObjectKind::ALL.iter();
        let kind = kinds.find(|kind| kind.word() == word).ok_or(BadObjectId)?;
        if let Some(which) = rest.strip_prefix(NEW) {
            return unborn(*kind, which);
        }
        let inside = || rest.split_once('/').ok_or(BadObjectId);
        let pair = || {
            let (clip, part) = inside()?;
            Ok::<_, BadObjectId>((number(clip)?, number(part)?))
        };
        Ok(match kind {
            ObjectKind::Project => return Err(BadObjectId),
            ObjectKind::Media => Self::Media(number(rest)?),
            ObjectKind::Track => Self::Track(number(rest)?),
            ObjectKind::Clip => Self::Clip(number(rest)?),
            ObjectKind::Effect => Self::Effect(number(rest)?),
            ObjectKind::EffectFolder => Self::EffectFolder(number(rest)?),
            ObjectKind::SharedEffect => Self::SharedEffect(number(rest)?),
            ObjectKind::Mask => Self::Mask(number(rest)?),
            ObjectKind::Motion => Self::Motion(number(rest)?),
            ObjectKind::Transition => Self::Transition(number(rest)?),
            ObjectKind::Marker => Self::Marker(number(rest)?),
            ObjectKind::Compound => Self::Compound(number(rest)?),
            ObjectKind::Table => Self::Table(number(rest)?),
            ObjectKind::TrackedObject => Self::TrackedObject(number(rest)?),
            ObjectKind::LinkGroup => Self::LinkGroup(number(rest)?),
            ObjectKind::Format => Self::Format(FormatId::new(rest).map_err(|_| BadObjectId)?),
            ObjectKind::Look => {
                let (compound, look) = inside()?;
                Self::Look {
                    compound: number(compound)?,
                    look: LookId::new(look).map_err(|_| BadObjectId)?,
                }
            }
            ObjectKind::Pin => pair().map(|(clip, pin)| Self::Pin { clip, pin })?,
            ObjectKind::Zone => pair().map(|(clip, zone)| Self::Zone { clip, zone })?,
            ObjectKind::Force => pair().map(|(clip, force)| Self::Force { clip, force })?,
            ObjectKind::Instrument => Self::Instrument(number(rest)?),
            ObjectKind::Pattern => Self::Pattern(number(rest)?),
            ObjectKind::Note => Self::Note(number(rest)?),
        })
    }
}

impl JsonSchema for ObjectId {
    fn schema_name() -> Cow<'static, str> {
        "ObjectId".into()
    }

    fn schema_id() -> Cow<'static, str> {
        concat!(module_path!(), "::ObjectId").into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let patterns = ObjectKind::ALL.iter().map(|kind| {
            let pattern = kind.pattern();
            pattern[1..pattern.len() - 1].to_owned()
        });
        let pattern = format!(
            "^({}|[a-z_]+:{NEW}[0-9]+(/[^/]+)?)$",
            patterns.collect::<Vec<_>>().join("|")
        );
        json_schema!({
            "description": "Объект документа: вид и номер. «clip:12», «look:5/look-2», «pin:12/3». В ответе на пробу бывает \
                            и то, чего в проекте ещё нет: «clip:new-2».",
            "type": "string",
            "pattern": pattern,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// По объекту каждого вида.
    fn one_of_each() -> Vec<ObjectId> {
        let look = LookId::new("look-2").unwrap();
        let format = FormatId::new("format-1").unwrap();
        vec![
            ObjectId::Project,
            ObjectId::Media(1),
            ObjectId::Track(2),
            ObjectId::Clip(3),
            ObjectId::Effect(4),
            ObjectId::EffectFolder(5),
            ObjectId::SharedEffect(6),
            ObjectId::Mask(7),
            ObjectId::Motion(8),
            ObjectId::Transition(9),
            ObjectId::Marker(10),
            ObjectId::Compound(11),
            ObjectId::Look { compound: 11, look },
            ObjectId::Format(format),
            ObjectId::Table(12),
            ObjectId::TrackedObject(13),
            ObjectId::LinkGroup(14),
            ObjectId::Pin { clip: 3, pin: 1 },
            ObjectId::Zone { clip: 3, zone: 1 },
            ObjectId::Force { clip: 3, force: 1 },
            ObjectId::Instrument(15),
            ObjectId::Pattern(16),
            ObjectId::Note(17),
        ]
    }

    #[test]
    fn every_kind_is_told_from_the_others_and_read_back() {
        let objects = one_of_each();
        let kinds: Vec<_> = objects.iter().map(ObjectId::kind).collect();
        assert_eq!(kinds, ObjectKind::ALL, "вид, у которого нет своего имени");
        for object in &objects {
            let text = serde_json::to_value(object).unwrap();
            assert_eq!(serde_json::from_value::<ObjectId>(text).unwrap(), *object);
            let word = serde_json::to_value(object.kind()).unwrap();
            assert_eq!(word, object.kind().word());
        }
        let names: std::collections::BTreeSet<_> =
            objects.iter().map(ToString::to_string).collect();
        assert_eq!(names.len(), objects.len());
        assert!(names.contains("clip:3") && names.contains("look:11/look-2"));
    }

    /// Имя того, чего ещё нет, не спутать с номером того, что есть.
    #[test]
    fn an_unborn_object_has_a_name_of_its_own() {
        for name in [
            "clip:new-3",
            "track:new-1",
            "pin:new-2/3",
            "look:new-1/look-2",
        ] {
            let object: ObjectId = name.parse().unwrap();
            assert!(matches!(object, ObjectId::New { .. }), "{name}");
            assert_eq!(object.to_string(), name);
            assert_eq!(object.kind().word(), name.split_once(':').unwrap().0);
        }
        for broken in [
            "project:new-1",
            "format:new-1",
            "clip:new-",
            "clip:new-01",
            "clip:new--1",
            "clip:new-1/2",
            "pin:new-1",
            "pin:new-1/x",
            "look:new-1/",
        ] {
            assert_eq!(broken.parse::<ObjectId>(), Err(BadObjectId), "{broken}");
        }
    }

    #[test]
    fn a_name_of_nothing_is_refused() {
        for broken in [
            "",
            "clip",
            "clip:",
            "clip:-1",
            "clip:007",
            "clip:1/2",
            "pin:3",
            "pin:3/",
            "look:5",
            "project:1",
            "photo:1",
            "Clip:1",
            " clip:1",
            "clip:18446744073709551616",
        ] {
            assert_eq!(broken.parse::<ObjectId>(), Err(BadObjectId), "{broken}");
        }
    }
}
