//! Частицы клипа: набор, ручки, с кем они встречаются и чем нарисованы.
use super::{
    Around, Wire,
    copies::Mark,
    field,
    ids::{ClipRef, KEY_PATTERN, Key, MediaRef},
    knobs::{KnobValues, check_values, values_of},
    mirror,
    time::Length,
    tracks::KnobTracks,
};
use crate::{fault::Fault, reasons};
use document::model::simulation::{
    MeetingKind as ModelMeeting, ParticleKnob, ParticlePicture as ModelPicture, ParticlePreset,
    PastSpan as ModelPast, Simulation, SimulationParts,
};
use property::{Id, Knob, KnobValue};
use schemars::{JsonSchema, Schema, SchemaGenerator, generate::Contract, json_schema};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Чем нарисована каждая частица, когда у неё своя картинка.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ParticlePicture {
    /// Картинка файла.
    Media(MediaRef),
    /// Клип монтажа, разрезанный — всеми кусками.
    Clips(Vec<ClipRef>),
}

impl ParticlePicture {
    fn of(model: &ModelPicture) -> Self {
        match model {
            ModelPicture::Media(media) => Self::Media(MediaRef::write(media)),
            ModelPicture::Clips(clips) => Self::Clips(Wire::write(clips)),
        }
    }
}

/// Ключи частиц, какими они были до одного из разрезов: кадр зависит от всего, что было раньше.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct PastSpan {
    /// На сколько тогдашнее начало клипа раньше нынешнего.
    pub before: Length,
    pub animation: KnobTracks,
}

impl PastSpan {
    fn of(model: &ModelPast) -> Self {
        let ModelPast { keyframes, before } = model;
        Self {
            before: Wire::write(before),
            animation: Wire::write(keyframes),
        }
    }
}

/// Имя готового набора частиц.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PresetName(pub Key);

impl PresetName {
    fn names() -> Vec<&'static str> {
        ParticlePreset::all()
            .iter()
            .map(|preset| preset.id().as_str())
            .collect()
    }

    fn preset(&self) -> Result<&'static ParticlePreset, Fault> {
        let known = self.0.id().and_then(ParticlePreset::find);
        known.ok_or_else(|| {
            Fault::new(reasons::VALUE_UNKNOWN_NAME)
                .with("got", self.0.0.as_str())
                .with("allowed", Self::names())
        })
    }
}

impl JsonSchema for PresetName {
    fn schema_name() -> Cow<'static, str> {
        "PresetName".into()
    }

    /// В проекте от другой версии программы может лежать и набор, которого здесь нет: прочитать его имя можно, а
    /// поставить по нему частицы нельзя.
    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        let about = "Имя готового набора частиц.";
        if *generator.contract() == Contract::Serialize {
            return json_schema!({ "description": about, "type": "string", "pattern": KEY_PATTERN });
        }
        json_schema!({ "description": about, "type": "string", "enum": Self::names() })
    }
}

/// Частицы клипа. Неназванные ручки стоят на заводских значениях или как в наборе.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Particles {
    /// Готовый набор: из него берётся всё, что здесь не названо.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<PresetName>,
    pub values: KnobValues,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub animation: KnobTracks,
    #[serde(skip_serializing_if = "Vec::is_empty", skip_deserializing)]
    pub past: Vec<PastSpan>,
    /// Клип, с которого летят частицы; разрезанный — всеми кусками. Ставит его `particles.set_source`.
    #[serde(skip_serializing_if = "Vec::is_empty", skip_deserializing)]
    pub source: Vec<ClipRef>,
    /// Своя картинка: её ставят `particles.use_media` и `particles.use_clip`.
    #[serde(skip_serializing_if = "Option::is_none", skip_deserializing)]
    pub picture: Option<ParticlePicture>,
    /// На кого частицы садятся: `particles.set_meeting`.
    #[serde(skip_serializing_if = "Vec::is_empty", skip_deserializing)]
    pub lands_on: Vec<ClipRef>,
    /// Кто закрывает собой дальние: `particles.set_meeting`.
    #[serde(skip_serializing_if = "Vec::is_empty", skip_deserializing)]
    pub behind: Vec<ClipRef>,
    #[serde(skip_serializing_if = "Vec::is_empty", skip_deserializing)]
    pub forces: Vec<Mark>,
}

fn described(id: Id) -> Option<&'static Knob> {
    ParticleKnob::all().iter().find(|knob| knob.id() == id)
}

impl Wire for Particles {
    type Model = Simulation;

    fn read(self, around: &Around<'_>) -> Result<Simulation, Fault> {
        let preset = self.preset.as_ref().map(PresetName::preset).transpose();
        let preset = preset.map_err(|fault| fault.inside("preset"))?;
        let frame = around.project.settings().frame_size();
        let ready = preset.map(|preset| match around.struck() {
            Some(struck) => preset.at_hits_of(struck, frame),
            None => preset.simulation(frame),
        });
        let mut values = ready.map_or_else(Default::default, |ready| ready.values().clone());
        let own = field!(around, self.values, "values");
        check_values(&own, described)?;
        self.animation.check(described)?;
        values.extend(own);
        // Чьими ударами рождаются частицы, говорит сама команда: ручка обязана с ней сойтись.
        if around.struck().is_some() {
            let hits = Id::new("hits").map(KnobValue::Choice);
            values.extend(hits.map(|hits| (ParticleKnob::Origin.id(), hits)));
        }
        let parts = SimulationParts {
            preset: preset.map(ParticlePreset::id),
            source: around.struck().into_iter().collect(),
            ..SimulationParts::default()
        };
        let animation = field!(around, self.animation, "animation");
        Ok(Simulation::restored(&values, animation, parts))
    }

    /// Рядом с набором названы все ручки: опущенная значила бы «как в наборе», а не «как обычно».
    fn write(model: &Simulation) -> Self {
        let met = |kind| model.met(kind).iter().map(ClipRef::write).collect();
        let forces = model.labelled_forces().map(|(force, label)| Mark {
            number: force.value(),
            label,
        });
        let mut values = model.values().clone();
        if model.preset().is_some() {
            values.extend(values_of(ParticleKnob::all(), |knob| model.constant(knob)));
        }
        Self {
            preset: model.preset().map(|preset| PresetName(Key::write(&preset))),
            values: KnobValues::write(&values),
            animation: KnobTracks::write(model.keyframes()),
            past: model.past().spans().iter().map(PastSpan::of).collect(),
            source: model.source().iter().map(ClipRef::write).collect(),
            picture: model.picture().map(ParticlePicture::of),
            lands_on: met(ModelMeeting::LandsOn),
            behind: met(ModelMeeting::GoesBehind),
            forces: forces.collect(),
        }
    }
}

mirror! {
    /// Как частицы встречаются с чужим клипом.
    enum MeetingKind = ModelMeeting {
        /// Садятся на него.
        LandsOn,
        /// Уходят за него.
        GoesBehind,
    }
}

mirror! {
    /// Что сила делает с частицами.
    enum ForcePush = document::model::simulation::ForcePush { Attract, Vortex, Blow }
}
