//! Ручки графики, вынесенные наружу, в файле проекта: их список у графики и значения у каждой копии.
use super::numbers::Number;
use super::{
    error::LoadError,
    keyframes::{AnimatedParameterFile, knob_animation_file, knob_animation_of},
    knobs::{KnobValueFile, KnobValuesFile, knob_id_of, knob_values_file, knob_values_of},
    leads::{KnobAddressFile, address_file, address_of},
};
use crate::model::{
    ids::{ClipId, MediaId},
    lead::KnobAddress,
    outside::{OutsideChoices, OutsideKnob, OutsideWhat, Socket},
};
use property::Id;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutsideKnobFile {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Куски одного клипа делят одну ручку.
    pub sockets: Vec<SocketFile>,
    /// Ручку убрали из списка, а значения копий ждут её возвращения.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// Место внутри графики.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SocketFile {
    /// Текст титра.
    Words(Number),
    /// Картинка клипа.
    Picture(Number),
    Knob(KnobAddressFile),
}

/// Что поменяла у себя одна копия.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OutsideChoicesFile {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub words: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub pictures: BTreeMap<String, Number>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: KnobValuesFile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation: Vec<AnimatedParameterFile<KnobValueFile>>,
}

impl OutsideChoicesFile {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

pub(super) fn knob_file(knob: &OutsideKnob) -> OutsideKnobFile {
    let sockets = knob.sockets.iter().map(|socket| {
        let clip = socket.clip;
        match socket.what {
            OutsideWhat::Words => SocketFile::Words(clip.into()),
            OutsideWhat::Picture => SocketFile::Picture(clip.into()),
            OutsideWhat::Knob(knob) => SocketFile::Knob(address_file(&KnobAddress { clip, knob })),
        }
    });
    OutsideKnobFile {
        id: knob.id.as_str().to_owned(),
        name: knob.name.clone(),
        sockets: sockets.collect(),
        hidden: !knob.is_shown,
    }
}

/// Ручка, которой редактор не знает, пропускается: на картинке её просто нечем крутить.
pub(super) fn knob_of(file: &OutsideKnobFile) -> Result<OutsideKnob, LoadError> {
    let sockets = file.sockets.iter().filter_map(|socket| {
        let place = |clip: Number, what| Socket {
            clip: ClipId::from(clip),
            what,
        };
        Some(match socket {
            SocketFile::Words(clip) => place(*clip, OutsideWhat::Words),
            SocketFile::Picture(clip) => place(*clip, OutsideWhat::Picture),
            SocketFile::Knob(address) => {
                let KnobAddress { clip, knob } = address_of(address)?;
                let what = OutsideWhat::Knob(knob);
                Socket { clip, what }
            }
        })
    });
    Ok(OutsideKnob {
        id: knob_id_of(&file.id)?,
        name: file.name.clone(),
        sockets: sockets.collect(),
        is_shown: !file.hidden,
    })
}

pub(super) fn choices_file(choices: &OutsideChoices) -> OutsideChoicesFile {
    let name = |id: &Id| id.as_str().to_owned();
    let words = choices.words().iter();
    let pictures = choices.pictures().iter();
    OutsideChoicesFile {
        words: words.map(|(id, words)| (name(id), words.clone())).collect(),
        pictures: pictures
            .map(|(id, media)| (name(id), media.into()))
            .collect(),
        values: knob_values_file(choices.values()),
        animation: knob_animation_file(choices.keyframes()),
    }
}

pub(super) fn choices_of(file: &OutsideChoicesFile) -> Result<OutsideChoices, LoadError> {
    let words = file.words.iter();
    let words = words.map(|(id, words)| Ok((knob_id_of(id)?, words.clone())));
    let pictures = file.pictures.iter();
    let pictures = pictures.map(|(id, media)| Ok((knob_id_of(id)?, MediaId::from(*media))));
    Ok(OutsideChoices::restored(
        words.collect::<Result<_, LoadError>>()?,
        pictures.collect::<Result<_, LoadError>>()?,
        knob_values_of(&file.values)?,
        knob_animation_of(&file.animation)?,
    ))
}
