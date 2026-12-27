//! Формулы ручек в файле проекта: текст, версия языка, зерно и ссылки по постоянным номерам.
use super::{
    error::LoadError,
    keyframes::{
        KeyFile, PathKeyFile, RepeatFile, knob_keys_file, knob_track_of, path_keys_file,
        path_track_of, repeat_file,
    },
    knobs::{KnobValueFile, knob_value_file, knob_value_of},
    leads::{KnobAddressFile, address_file, address_of},
};
use crate::model::lead::{FormulaLink, KeptKeys, KeptMotion, LeadFormula};
use formula::{Kind, Repeats};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormulaFile {
    pub text: String,
    /// Версия языка: по ней формула считается и тогда, когда язык уйдёт вперёд.
    pub language: u32,
    /// От него зависит всё случайное.
    pub seed: u32,
    pub gives: KindFile,
    /// У каждой копии клипа свой ответ.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub per_copy: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<FormulaLinkFile>,
    /// Движение, которое было у ручки до того, как формулу превратили в ключи.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<KeptMotionFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormulaLinkFile {
    pub name: String,
    pub kind: KindFile,
    /// Куски ведущей ручки. Пусто — её удалили.
    #[serde(default)]
    pub pieces: Vec<KnobAddressFile>,
}

/// Вид значения: сколько в нём чисел и числа ли это.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindFile {
    Flag,
    Number,
    Vector2,
    Vector3,
    Vector4,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeptMotionFile {
    pub own: KnobValueFile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KeyFile<KnobValueFile>>,
    /// Ключи места: у них есть изгиб. Вместе с `keys` не бывают.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<PathKeyFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<RepeatFile>,
}

impl From<Kind> for KindFile {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Flag => Self::Flag,
            Kind::Number => Self::Number,
            Kind::Vector(2) => Self::Vector2,
            Kind::Vector(3) => Self::Vector3,
            Kind::Vector(_) => Self::Vector4,
        }
    }
}

impl From<KindFile> for Kind {
    fn from(kind: KindFile) -> Self {
        match kind {
            KindFile::Flag => Self::Flag,
            KindFile::Number => Self::Number,
            KindFile::Vector2 => Self::Vector(2),
            KindFile::Vector3 => Self::Vector(3),
            KindFile::Vector4 => Self::Vector(4),
        }
    }
}

pub(super) fn formula_file(formula: &LeadFormula) -> FormulaFile {
    let links = formula.links().iter().map(|link| FormulaLinkFile {
        name: link.name.clone(),
        kind: link.kind.into(),
        pieces: link.pieces.iter().map(address_file).collect(),
    });
    FormulaFile {
        text: formula.text().to_owned(),
        language: formula.version(),
        seed: formula.seed(),
        gives: formula.gives().into(),
        per_copy: formula.repeats() == Repeats::PerCopy,
        links: links.collect(),
        before: formula.before().map(|before| kept_file(before)),
    }
}

/// Текст с ошибкой и версия новее программы не мешают открыть проект: ручка держит своё значение, а инспектор
/// говорит почему.
pub(super) fn formula_of(file: &FormulaFile) -> Result<LeadFormula, LoadError> {
    let links = file.links.iter().map(|link| FormulaLink {
        name: link.name.clone(),
        kind: link.kind.into(),
        pieces: link.pieces.iter().filter_map(address_of).collect(),
    });
    let formula = LeadFormula::restored(
        file.text.clone(),
        file.language,
        file.seed,
        file.gives.into(),
        links.collect(),
    );
    let formula = formula.standing(if file.per_copy {
        Repeats::PerCopy
    } else {
        Repeats::Once
    });
    let before = file.before.as_ref().map(kept_of).transpose()?;
    Ok(formula.with_before(before.map(Arc::new)))
}

fn kept_file(kept: &KeptMotion) -> KeptMotionFile {
    let own = knob_value_file(&kept.own);
    match &kept.keys {
        KeptKeys::Knob(track) => KeptMotionFile {
            own,
            keys: knob_keys_file(track),
            path: Vec::new(),
            repeat: repeat_file(track.repeat()),
        },
        KeptKeys::Path(track) => KeptMotionFile {
            own,
            keys: Vec::new(),
            path: path_keys_file(track),
            repeat: repeat_file(track.repeat()),
        },
    }
}

fn kept_of(file: &KeptMotionFile) -> Result<KeptMotion, LoadError> {
    Ok(KeptMotion {
        own: knob_value_of(&file.own)?,
        keys: if file.path.is_empty() {
            KeptKeys::Knob(knob_track_of(&file.keys, file.repeat)?)
        } else {
            KeptKeys::Path(path_track_of(&file.path, file.repeat)?)
        },
    })
}
