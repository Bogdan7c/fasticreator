//! Связи ручек в файле проекта: кто ведёт, как пересчитать, на сколько опоздать.
use super::formulas::{FormulaFile, formula_file, formula_of};
use super::numbers::Number;
use super::{
    error::LoadError,
    knobs::knob_id_of,
    motions::{EarFile, ear_file, ear_of},
    schema::is_default,
    text::{finite, named_in_file},
};
use crate::model::{
    ids::{ClipId, EffectId, MaskId},
    keyframe::{KeyframeParameter, StyleParameter, TimeShift},
    lead::{KnobAddress, Lead, LeadScale, LeadSource, LeadWay},
    mask::MaskParameter,
    text::TextParameter,
    time::Time,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeadFile {
    #[serde(flatten)]
    pub source: LeadSourceFile,
    pub way: LeadWayFile,
    pub scale: LeadScaleFile,
    #[serde(default, skip_serializing_if = "is_default")]
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum LeadSourceFile {
    Knob {
        /// Куски ведущей ручки: клип с ней могли разрезать.
        pieces: Vec<KnobAddressFile>,
        #[serde(default, skip_serializing_if = "is_default")]
        delay_ticks: i64,
    },
    Sound(EarFile),
    Formula(Box<FormulaFile>),
}

/// Ручка другого клипа.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnobAddressFile {
    pub clip: Number,
    #[serde(flatten)]
    pub knob: KnobFile,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "owner", rename_all = "snake_case")]
pub enum KnobFile {
    Position,
    Style { knob: String },
    Effect { effect: Number, knob: String },
    Mask { mask: Number, knob: String },
    Text { knob: String },
    Shape { knob: String },
    Paint { knob: String },
    Pin { knob: String },
    Copies { knob: String },
    Particles { knob: String },
    Physics { knob: String },
    Outside { knob: String },
    Instrument { knob: String },
}

named_in_file!(LeadWayFile, LeadWay: Instead, OnTop);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadScaleFile {
    Numbers {
        from: [f32; 2],
        to: [f32; 2],
    },
    /// Доля чужого пути, проценты.
    Place(f32),
    Copy,
}

pub(super) fn lead_file(lead: &Lead) -> LeadFile {
    LeadFile {
        source: match &lead.source {
            LeadSource::Knob { pieces, delay } => LeadSourceFile::Knob {
                pieces: pieces.iter().map(address_file).collect(),
                delay_ticks: delay.ticks(),
            },
            LeadSource::Sound(ear) => LeadSourceFile::Sound(ear_file(ear)),
            LeadSource::Formula(formula) => {
                LeadSourceFile::Formula(Box::new(formula_file(formula)))
            }
        },
        way: lead.way.into(),
        scale: match lead.scale {
            LeadScale::Numbers { from, to } => LeadScaleFile::Numbers { from, to },
            LeadScale::Place { share } => LeadScaleFile::Place(share),
            LeadScale::Copy => LeadScaleFile::Copy,
        },
        disabled: !lead.is_on,
    }
}

pub(super) fn lead_of(file: &LeadFile) -> Result<Lead, LoadError> {
    let source = match &file.source {
        LeadSourceFile::Knob {
            pieces,
            delay_ticks,
        } => LeadSource::Knob {
            // Ручка, которой в этой версии нет, вести не может: останутся прочие куски.
            pieces: pieces.iter().filter_map(address_of).collect(),
            delay: TimeShift::between(Time::ZERO, Time::from_ticks(*delay_ticks)),
        },
        LeadSourceFile::Sound(ear) => LeadSource::Sound(ear_of(ear)?),
        LeadSourceFile::Formula(file) => LeadSource::Formula(Box::new(formula_of(file)?)),
    };
    let pair = |[one, another]: [f32; 2]| Ok::<_, LoadError>([finite(one)?, finite(another)?]);
    let scale = match file.scale {
        LeadScaleFile::Numbers { from, to } => LeadScale::Numbers {
            from: pair(from)?,
            to: pair(to)?,
        },
        LeadScaleFile::Place(share) => LeadScale::Place {
            share: finite(share)?,
        },
        LeadScaleFile::Copy => LeadScale::Copy,
    };
    let mut lead = Lead::new(source, file.way.into(), scale);
    lead.is_on = !file.disabled;
    Ok(lead)
}

pub(super) fn address_file(address: &KnobAddress) -> KnobAddressFile {
    KnobAddressFile {
        clip: address.clip.into(),
        knob: match address.knob {
            KeyframeParameter::Position => KnobFile::Position,
            KeyframeParameter::Style(knob) => KnobFile::Style {
                knob: knob.described().key().to_owned(),
            },
            KeyframeParameter::Effect { effect, key } => KnobFile::Effect {
                effect: effect.into(),
                knob: key.as_str().to_owned(),
            },
            KeyframeParameter::Mask { mask, parameter } => KnobFile::Mask {
                mask: mask.into(),
                knob: parameter.key().to_owned(),
            },
            KeyframeParameter::Text(knob) => KnobFile::Text {
                knob: knob.key().to_owned(),
            },
            KeyframeParameter::Shape(key) => KnobFile::Shape {
                knob: key.as_str().to_owned(),
            },
            KeyframeParameter::Paint(key) => KnobFile::Paint {
                knob: key.as_str().to_owned(),
            },
            KeyframeParameter::Copies(key) => KnobFile::Copies {
                knob: key.as_str().to_owned(),
            },
            KeyframeParameter::Simulation(key) => KnobFile::Particles {
                knob: key.as_str().to_owned(),
            },
            KeyframeParameter::Physics(key) => KnobFile::Physics {
                knob: key.as_str().to_owned(),
            },
            KeyframeParameter::Pin(key) => KnobFile::Pin {
                knob: key.as_str().to_owned(),
            },
            KeyframeParameter::Outside(key) => KnobFile::Outside {
                knob: key.as_str().to_owned(),
            },
            KeyframeParameter::Instrument(key) => KnobFile::Instrument {
                knob: key.as_str().to_owned(),
            },
        },
    }
}

pub(super) fn address_of(file: &KnobAddressFile) -> Option<KnobAddress> {
    let knob = match &file.knob {
        KnobFile::Position => KeyframeParameter::Position,
        KnobFile::Style { knob } => {
            let mut known = StyleParameter::ALL.into_iter();
            KeyframeParameter::Style(known.find(|one| one.described().key() == knob)?)
        }
        KnobFile::Effect { effect, knob } => KeyframeParameter::Effect {
            effect: EffectId::from(*effect),
            key: knob_id_of(knob).ok()?,
        },
        KnobFile::Mask { mask, knob } => KeyframeParameter::Mask {
            mask: MaskId::from(*mask),
            parameter: MaskParameter::from_key(knob)?,
        },
        KnobFile::Text { knob } => KeyframeParameter::Text(TextParameter::from_key(knob)?),
        KnobFile::Shape { knob } => KeyframeParameter::Shape(knob_id_of(knob).ok()?),
        KnobFile::Paint { knob } => KeyframeParameter::Paint(knob_id_of(knob).ok()?),
        KnobFile::Pin { knob } => KeyframeParameter::Pin(knob_id_of(knob).ok()?),
        KnobFile::Copies { knob } => KeyframeParameter::Copies(knob_id_of(knob).ok()?),
        KnobFile::Particles { knob } => KeyframeParameter::Simulation(knob_id_of(knob).ok()?),
        KnobFile::Physics { knob } => KeyframeParameter::Physics(knob_id_of(knob).ok()?),
        KnobFile::Outside { knob } => KeyframeParameter::Outside(knob_id_of(knob).ok()?),
        KnobFile::Instrument { knob } => KeyframeParameter::Instrument(knob_id_of(knob).ok()?),
    };
    Some(KnobAddress {
        clip: ClipId::from(file.clip),
        knob,
    })
}
