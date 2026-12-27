//! Готовые частицы: плитки вкладки Graphics.
use super::{ParticleKnob, Simulation, frame_ratio};
use crate::model::{ids::ClipId, settings::FrameSize};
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
    /// Чем отличаются те же частицы, когда вылетают от удара. Нет — от удара такие не летят.
    at_hits: Option<BTreeMap<String, toml::Value>>,
}

/// Готовый набор ручек.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticlePreset {
    id: Id,
    name: String,
    words: String,
    span: [f32; 4],
    values: KnobValues,
    at_hits: Option<KnobValues>,
}

#[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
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
        let read = |written: &BTreeMap<String, toml::Value>| {
            let mut values = KnobValues::new();
            for (key, written) in written {
                let knob = ParticleKnob::all()
                    .iter()
                    .find(|knob| knob.id().as_str() == key);
                let knob = knob.ok_or_else(|| format!("{name}: ручки «{key}» нет"))?;
                let value = written_value(knob, written)
                    .ok_or_else(|| format!("{name}: у ручки «{key}» такого значения не бывает"))?;
                values.insert(knob.id(), value);
            }
            Ok::<_, String>(values)
        };
        let values = read(&fields.values)?;
        let at_hits = fields.at_hits.as_ref().map(read).transpose()?;
        Ok(Self {
            id,
            name,
            words: fields.words,
            span: fields.span,
            values,
            at_hits,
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

    /// Наборы, которые вылетают от удара.
    pub fn for_hits() -> impl Iterator<Item = &'static Self> {
        PRESETS.iter().filter(|preset| preset.at_hits.is_some())
    }

    /// Те же частицы, но от каждого удара клипа `struck`: чем он сильнее, тем их больше.
    pub fn at_hits_of(&self, struck: ClipId, frame: FrameSize) -> Simulation {
        let mut own = self.clone();
        own.values.extend(self.at_hits.clone().unwrap_or_default());
        let mut fresh = own.simulation(frame);
        let hits = Id::new("hits").map(KnobValue::Choice);
        for (knob, value) in [
            (ParticleKnob::Origin, hits),
            // До первого удара лететь нечему.
            (ParticleKnob::Earlier, Some(KnobValue::Number(0.0))),
            (ParticleKnob::Wraps, Some(KnobValue::Flag(false))),
        ] {
            if let Some(value) = value {
                fresh.set_constant(knob.id(), &value);
            }
        }
        *fresh.source_mut() = vec![struck];
        fresh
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
