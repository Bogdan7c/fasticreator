//! Готовые частицы: плитки вкладки Graphics.
use super::{ParticleKnob, Simulation, frame_ratio};
use crate::model::settings::FrameSize;
use effect_catalog::KnobValues;
use property::{Id, KnobKind, KnobValue, Unit, description::written_value};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PresetList {
    preset: Vec<PresetFields>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PresetFields {
    id: String,
    name: String,
    /// Чем ещё это ищут.
    words: String,
    /// Середина и стороны источника в долях кадра.
    span: [f32; 4],
    values: BTreeMap<String, toml::Value>,
}

/// Готовый набор ручек.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticlePreset {
    id: Id,
    name: String,
    words: String,
    span: [f32; 4],
    values: KnobValues,
}

static PRESETS: LazyLock<Vec<ParticlePreset>> = LazyLock::new(|| {
    read(include_str!("presets.toml"))
        .unwrap_or_else(|error| panic!("готовые частицы не читаются: {error}"))
});

fn read(text: &str) -> Result<Vec<ParticlePreset>, String> {
    let list: PresetList = toml::from_str(text).map_err(|error| error.to_string())?;
    list.preset.into_iter().map(ParticlePreset::read).collect()
}

impl ParticlePreset {
    /// Все наборы в порядке плиток.
    pub fn all() -> &'static [Self] {
        &PRESETS
    }

    pub fn find(id: Id) -> Option<&'static Self> {
        PRESETS.iter().find(|preset| preset.id == id)
    }

    fn read(fields: PresetFields) -> Result<Self, String> {
        let name = fields.name;
        let id = Id::new(&fields.id).ok_or_else(|| format!("{name}: имя не годится"))?;
        let mut values = KnobValues::new();
        for (key, written) in &fields.values {
            let knob = ParticleKnob::all()
                .iter()
                .find(|knob| knob.id().as_str() == key);
            let knob = knob.ok_or_else(|| format!("{name}: ручки «{key}» нет"))?;
            let value = written_value(knob, written)
                .ok_or_else(|| format!("{name}: у ручки «{key}» такого значения не бывает"))?;
            values.insert(knob.id(), value);
        }
        Ok(Self {
            id,
            name,
            words: fields.words,
            span: fields.span,
            values,
        })
    }

    pub const fn id(&self) -> Id {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn words(&self) -> &str {
        &self.words
    }

    /// Летят ли частицы из одного места: тогда плитку бросают туда, где оно должно быть.
    pub fn is_aimed(&self) -> bool {
        self.span == [0.0; 4]
    }

    /// Частицы для кадра такого размера: в 4K они вдвое больше, чем в 1080p, и летят вдвое быстрее.
    pub fn simulation(&self, frame: FrameSize) -> Simulation {
        let ratio = frame_ratio(frame);
        let mut fresh = Simulation {
            preset: Some(self.id),
            ..Simulation::default()
        };
        for knob in ParticleKnob::all() {
            let own = self.values.get(&knob.id()).cloned();
            let own = own.unwrap_or_else(|| knob.default());
            let is_measured = match knob.kind() {
                KnobKind::Number(number) => number.unit() == Unit::Pixels,
                KnobKind::Vector(vector) => vector.unit() == Unit::Pixels,
                _ => false,
            };
            let fitted = if is_measured {
                // Десятых долей пикселя хватает даже мелким частицам.
                own.map(|part| (part * ratio * 10.0).round() / 10.0)
            } else {
                own
            };
            fresh.set_constant(knob.id(), &fitted);
        }
        let [x, y, width, height] = self.span;
        let sides = [frame.width() as f32, frame.height() as f32];
        for (knob, [across, down]) in [
            (ParticleKnob::Place, [x, y]),
            (ParticleKnob::Sides, [width, height]),
        ] {
            let on_frame = [(across * sides[0]).round(), (down * sides[1]).round()];
            fresh.set_constant(knob.id(), &KnobValue::Vector2(on_frame));
        }
        fresh
    }
}
