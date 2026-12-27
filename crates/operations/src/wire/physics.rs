//! Копии, частицы, физика и булавки клипа: всё, что целиком состоит из ручек, их ключей и ссылок на соседей.
use super::{
    Around, Wire,
    amounts::ClipPoint,
    field,
    ids::{ClipRef, Key, MediaRef},
    is_default,
    keys::{KnobKey, Repeat, track_of},
    knobs::{KnobValues, check_values},
    leads::Lead,
    mirror,
    time::{ClipMoment, Length},
};
use crate::{fault::Fault, reasons};
use document::model::{
    copies::{self, Copies as ModelCopies, ZoneNumber},
    keyframe::{KeyValue, Keyframe, KeyframeTrack, KnobKeyframes, ParameterTracks},
    lead::Lead as ModelLead,
    physics::{Grip as ModelGrip, Physics as ModelPhysics, PhysicsKnob},
    simulation::{
        ForceNumber, MeetingKind as ModelMeeting, ParticleKnob, ParticlePicture as ModelPicture,
        PastKeys, PastSpan as ModelPast, Simulation, SimulationParts,
    },
};
use property::{Id, Knob};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Движение одной ручки: её ключи, повтор после последнего и тот, кто её ведёт.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct KnobMotion {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KnobKey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead: Option<Lead>,
}

/// Движения ручек по именам.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct KnobTracks(pub BTreeMap<Key, KnobMotion>);

/// То же у ручек, где значение всегда число: титр, вид клипа, маска.
pub type NumberTracks = KnobTracks;

impl KnobTracks {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Сверяет имена ручек с описаниями.
    fn check<'a>(&self, described: impl Fn(Id) -> Option<&'a Knob>) -> Result<(), Fault> {
        let mut names = self.0.keys();
        let stranger = names.find(|name| name.id().and_then(&described).is_none());
        stranger.map_or(Ok(()), |name| {
            let unknown = Fault::new(reasons::KNOB_UNKNOWN);
            Err(unknown.inside(&name.0).inside("animation"))
        })
    }

    /// Собирает дорожки. `parameter` переводит имя ручки, а значение каждого ключа обязано подойти её виду.
    pub(super) fn read_with<K, V>(
        self,
        parameter: impl Fn(&str) -> Result<K, Fault>,
        around: &Around<'_>,
    ) -> Result<ParameterTracks<K, V>, Fault>
    where
        K: Ord + Copy,
        V: KeyValue,
    {
        let mut tracks = Vec::new();
        let mut leads: Vec<(K, ModelLead)> = Vec::new();
        for (name, motion) in self.0 {
            let inside = |fault: Fault| fault.inside(&name.0);
            let own = parameter(&name.0).map_err(inside)?;
            if !motion.keys.is_empty() {
                let track = track_of(motion.keys, motion.repeat, around).map_err(inside)?;
                tracks.push((own, converted(&track).map_err(inside)?));
            }
            let lead = field!(around, motion.lead, "lead");
            leads.extend(lead.map(|lead| (own, lead)));
        }
        Ok(ParameterTracks::from_tracks(tracks).led_by(leads))
    }
}

/// Дорожка с тем видом значений, какой хранит владелец ручки.
fn converted<V: KeyValue>(
    track: &KeyframeTrack<property::KnobValue>,
) -> Result<KeyframeTrack<V>, Fault> {
    let wrong = || Fault::new(reasons::KNOB_VALUE_WRONG).inside("keys");
    let keys = track.keys().iter().map(|key| {
        Ok(Keyframe {
            at: key.at,
            value: V::from_knob(&key.value).ok_or_else(wrong)?,
            easing: key.easing,
        })
    });
    let keys = keys.collect::<Result<Vec<_>, Fault>>()?;
    let made = KeyframeTrack::from_keys(keys).map_err(crate::refusals::fault_of_keyframe)?;
    Ok(made.repeating(track.repeat()))
}

/// Движения ручек, которые хранит этот владелец.
pub(crate) fn tracks_of_numbers<K, V>(
    tracks: &ParameterTracks<K, V>,
    name: impl Fn(K) -> &'static str,
) -> KnobTracks
where
    K: Ord + Copy,
    V: KeyValue,
{
    tracks_of(tracks.iter(), tracks.leads(), name)
}

/// То же из отдельных дорожек и ведущих.
pub(crate) fn tracks_of<'a, K: Copy, V: KeyValue + 'a>(
    tracks: impl Iterator<Item = (K, &'a KeyframeTrack<V>)>,
    leads: impl Iterator<Item = (K, &'a ModelLead)>,
    name: impl Fn(K) -> &'static str,
) -> KnobTracks {
    let mut all: BTreeMap<Key, KnobMotion> = BTreeMap::new();
    for (parameter, track) in tracks {
        let keys = track.keys().iter().map(|key| {
            KnobKey::write(&Keyframe {
                at: key.at,
                value: key.value.as_knob(),
                easing: key.easing,
            })
        });
        let motion = all.entry(Key(name(parameter).to_owned())).or_default();
        motion.keys = keys.collect();
        motion.repeat = Wire::write(&track.repeat());
    }
    for (parameter, lead) in leads {
        let motion = all.entry(Key(name(parameter).to_owned())).or_default();
        motion.lead = Some(Lead::write(lead));
    }
    KnobTracks(all)
}

impl Wire for KnobTracks {
    type Model = KnobKeyframes;

    fn read(self, around: &Around<'_>) -> Result<KnobKeyframes, Fault> {
        let name = |name: &str| Id::new(name).ok_or_else(|| Fault::unreadable("key"));
        self.read_with(name, around)
    }

    fn write(model: &KnobKeyframes) -> Self {
        tracks_of_numbers(model, Id::as_str)
    }
}

/// Номер зоны или силы внутри клипа и число в её подписи.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    /// Номер внутри клипа: из него складываются имена ручек — «zone-1-x», «force-1-strength».
    #[schemars(range(min = 1))]
    pub number: u64,
    /// Под каким числом её видит человек.
    pub label: u64,
}

fn mark<N>(mark: &Mark, number: impl Fn(u64) -> Option<N>) -> Result<(N, u64), Fault> {
    let broken = || Fault::unreadable("number").inside("number");
    Ok((number(mark.number).ok_or_else(broken)?, mark.label))
}

/// Копии клипа вместе с ключами их ручек.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Copies {
    pub values: KnobValues,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    pub animation: KnobTracks,
    /// Клип с фигурой, по которой стоят копии; разрезанный — всеми кусками.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guide: Vec<ClipRef>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<Mark>,
}

impl Wire for Copies {
    type Model = ModelCopies;

    fn read(self, around: &Around<'_>) -> Result<ModelCopies, Fault> {
        let zones = self.zones.iter().map(|zone| mark(zone, ZoneNumber::new));
        let zones = zones.collect::<Result<Vec<_>, _>>();
        let zones = zones.map_err(|fault| fault.inside("zones"))?;
        let values = field!(around, self.values, "values");
        check_values(&values, copies::described)?;
        self.animation.check(copies::described)?;
        Ok(ModelCopies::restored(
            &values,
            field!(around, self.animation, "animation"),
            field!(around, self.guide, "guide"),
            zones,
        ))
    }

    fn write(model: &ModelCopies) -> Self {
        let zones = model.labelled_zones().map(|(zone, label)| Mark {
            number: zone.value(),
            label,
        });
        Self {
            values: KnobValues::write(model.values()),
            animation: KnobTracks::write(model.keyframes()),
            guide: model.guide().iter().map(ClipRef::write).collect(),
            zones: zones.collect(),
        }
    }
}

mirror! {
    /// За что держится конец верёвки или шарнир.
    struct Grip = ModelGrip {
        /// Клип со всеми его кусками.
        pieces: Vec<ClipRef>,
        /// Точка нетронутого клипа.
        spot: ClipPoint,
    }
}

/// Физика клипа. Кем он в ней участвует, говорит ручка `acts`: «solid», «obstacle», «rope», «wind», «water» и другие.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Physics {
    pub values: KnobValues,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    pub animation: KnobTracks,
    /// Клипы, с которыми велено сталкиваться или не сталкиваться.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<ClipRef>,
    /// За кого держатся начало и конец линии, а у шарнира — кого он скрепляет.
    #[serde(skip_serializing_if = "is_default")]
    pub grips: [Option<Grip>; 2],
    /// Что звучит при ударе.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<MediaRef>,
    /// С этого момента от начала клипа падение лежит на ключах.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_keys: Option<ClipMoment>,
}

impl Wire for Physics {
    type Model = ModelPhysics;

    fn read(self, around: &Around<'_>) -> Result<ModelPhysics, Fault> {
        let values = field!(around, self.values, "values");
        check_values(&values, PhysicsKnob::described)?;
        self.animation.check(PhysicsKnob::described)?;
        let mut physics = ModelPhysics::restored(
            &values,
            field!(around, self.animation, "animation"),
            field!(around, self.named, "named"),
        );
        let grips: [Option<ModelGrip>; 2] = field!(around, self.grips, "grips");
        for (end, grip) in grips.into_iter().enumerate() {
            physics.set_grip(end, grip);
        }
        physics.set_sound(field!(around, self.sound, "sound"));
        physics.set_on_keys(field!(around, self.on_keys, "on_keys"));
        Ok(physics)
    }

    fn write(model: &ModelPhysics) -> Self {
        Self {
            values: KnobValues::write(model.values()),
            animation: KnobTracks::write(model.keyframes()),
            named: model.named().iter().map(ClipRef::write).collect(),
            grips: Wire::write(model.grips()),
            sound: Wire::write(&model.sound()),
            on_keys: Wire::write(&model.on_keys()),
        }
    }
}

/// Чем нарисована каждая частица, когда у неё своя картинка.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ParticlePicture {
    /// Картинка файла.
    Media(MediaRef),
    /// Клип монтажа, разрезанный — всеми кусками.
    Clips(Vec<ClipRef>),
}

impl Wire for ParticlePicture {
    type Model = ModelPicture;

    fn read(self, around: &Around<'_>) -> Result<ModelPicture, Fault> {
        Ok(match self {
            Self::Media(media) => ModelPicture::Media(field!(around, media, "media")),
            Self::Clips(clips) => ModelPicture::Clips(field!(around, clips, "clips")),
        })
    }

    fn write(model: &ModelPicture) -> Self {
        match model {
            ModelPicture::Media(media) => Self::Media(MediaRef::write(media)),
            ModelPicture::Clips(clips) => Self::Clips(Wire::write(clips)),
        }
    }
}

/// Ключи частиц, какими они были до одного из разрезов: кадр зависит от всего, что было раньше.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PastSpan {
    /// На сколько тогдашнее начало клипа раньше нынешнего.
    pub before: Length,
    pub animation: KnobTracks,
}

impl Wire for PastSpan {
    type Model = ModelPast;

    fn read(self, around: &Around<'_>) -> Result<ModelPast, Fault> {
        Ok(ModelPast {
            before: field!(around, self.before, "before"),
            keyframes: field!(around, self.animation, "animation"),
        })
    }

    fn write(model: &ModelPast) -> Self {
        let ModelPast { keyframes, before } = model;
        Self {
            before: Wire::write(before),
            animation: Wire::write(keyframes),
        }
    }
}

/// Частицы клипа. Неназванные ручки стоят на заводских значениях или как в наборе.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Particles {
    /// Готовый набор: «confetti», «snow» и другие. Из него берётся всё, что здесь не названо.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<Key>,
    pub values: KnobValues,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    pub animation: KnobTracks,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub past: Vec<PastSpan>,
    /// Клип, с которого летят частицы; разрезанный — всеми кусками.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub source: Vec<ClipRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<ParticlePicture>,
    /// На кого частицы садятся.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lands_on: Vec<ClipRef>,
    /// Кто закрывает собой дальние.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub behind: Vec<ClipRef>,
    /// Не названы — как в наборе.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forces: Option<Vec<Mark>>,
}

impl Wire for Particles {
    type Model = Simulation;

    fn read(self, around: &Around<'_>) -> Result<Simulation, Fault> {
        let preset: Option<Id> = field!(around, self.preset, "preset");
        // Набор, которого в программе нет, мог остаться от другой версии: сами частицы при этом целы.
        let ready = preset.and_then(document::model::simulation::ParticlePreset::find);
        let frame = around.project.settings().frame_size();
        let ready = ready.map(|preset| preset.simulation(frame));
        let mut values = ready
            .as_ref()
            .map(|ready| ready.values().clone())
            .unwrap_or_default();
        let own = field!(around, self.values, "values");
        check_values(&own, ParticleKnob::any)?;
        self.animation.check(ParticleKnob::any)?;
        values.extend(own);
        let forces = match self.forces {
            Some(forces) => {
                let forces = forces.iter().map(|force| mark(force, ForceNumber::new));
                let forces = forces.collect::<Result<Vec<_>, _>>();
                forces.map_err(|fault| fault.inside("forces"))?
            }
            None => ready.iter().flat_map(Simulation::labelled_forces).collect(),
        };
        let past: Vec<ModelPast> = field!(around, self.past, "past");
        let parts = SimulationParts {
            preset,
            past: PastKeys::restored(past),
            source: field!(around, self.source, "source"),
            picture: field!(around, self.picture, "picture"),
            lands_on: field!(around, self.lands_on, "lands_on"),
            behind: field!(around, self.behind, "behind"),
            forces,
        };
        let animation = field!(around, self.animation, "animation");
        Ok(Simulation::restored(&values, animation, parts))
    }

    fn write(model: &Simulation) -> Self {
        let met = |kind| model.met(kind).iter().map(ClipRef::write).collect();
        let forces = model.labelled_forces().map(|(force, label)| Mark {
            number: force.value(),
            label,
        });
        Self {
            preset: Wire::write(&model.preset()),
            values: KnobValues::write(model.values()),
            animation: KnobTracks::write(model.keyframes()),
            past: model.past().spans().iter().map(PastSpan::write).collect(),
            source: model.source().iter().map(ClipRef::write).collect(),
            picture: model.picture().map(ParticlePicture::write),
            lands_on: met(ModelMeeting::LandsOn),
            behind: met(ModelMeeting::GoesBehind),
            forces: Some(forces.collect()),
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

mirror! {
    enum ForceKind = document::model::physics::ForceKind {
        Gravity,
        Wind,
        Vortex,
        Push,
        Pull,
    }
}

mirror! {
    enum MatterKind = document::model::physics::MatterKind {
        Water,
        Honey,
        Jelly,
        Clay,
        Sand,
        Snow,
        Smoke,
        Fire,
    }
}

mirror! {
    enum JointKind = document::model::physics::JointKind {
        Hinge,
        /// Шарнир, который сам крутит.
        Motor,
    }
}

/// Клип и точка кадра, в которой его видно.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Held {
    pub clip: ClipRef,
    pub place: super::amounts::FramePoint,
}

impl Wire for Held {
    type Model = (
        document::model::ids::ClipId,
        document::model::mask::MaskVector,
    );

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        Ok((
            field!(around, self.clip, "clip"),
            field!(around, self.place, "place"),
        ))
    }

    fn write((clip, place): &Self::Model) -> Self {
        Self {
            clip: Wire::write(clip),
            place: Wire::write(place),
        }
    }
}
