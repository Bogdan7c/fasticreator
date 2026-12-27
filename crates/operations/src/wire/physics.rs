//! Физика клипа: кто он в ней, за что держится и какие бывают силы, вещества и связи.
use super::{
    Around, Wire,
    amounts::ClipPoint,
    field,
    ids::{ClipRef, MediaRef},
    is_default,
    knobs::{KnobValues, check_values},
    mirror,
    time::ClipMoment,
    tracks::KnobTracks,
};
use crate::fault::Fault;
use document::model::{
    physics::{Grip as ModelGrip, Physics as ModelPhysics, PhysicsKnob, PhysicsRole},
    simulation::frame_ratio,
};
use property::KnobValue;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
/// Неназванные ручки стоят так, как их поставил бы редактор клипу этой роли: у песка свой цвет, у дыма свой напор.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Physics {
    pub values: KnobValues,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub animation: KnobTracks,
    /// Клипы, с которыми велено сталкиваться или не сталкиваться: их вписывает `physics.toggle_name`.
    #[serde(skip_serializing_if = "Vec::is_empty", skip_deserializing)]
    pub named: Vec<ClipRef>,
    /// За кого держатся начало и конец линии, а у шарнира — кого он скрепляет.
    #[serde(skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub grips: [Option<Grip>; 2],
    /// Что звучит при ударе: `physics.set_sound`.
    #[serde(skip_serializing_if = "Option::is_none", skip_deserializing)]
    pub sound: Option<MediaRef>,
    /// С этого момента от начала клипа падение лежит на ключах: `physics.turn_into_keys`.
    #[serde(skip_serializing_if = "Option::is_none", skip_deserializing)]
    pub on_keys: Option<ClipMoment>,
}

/// Роль, которую называет ручка `acts`.
pub(crate) fn role_in(values: &effect_catalog::KnobValues) -> PhysicsRole {
    match values.get(&PhysicsKnob::Acts.id()) {
        Some(KnobValue::Choice(role)) => PhysicsRole::named(role.as_str()),
        _ => ModelPhysics::default().role(),
    }
}

/// Ручки, которые у этой роли с завода стоят не как у всех, в кадре, который в `ratio` раз больше обычного.
pub(crate) fn starts_of(role: PhysicsRole, ratio: f32) -> effect_catalog::KnobValues {
    let fresh = ModelPhysics::new(role);
    let own = role.own_starts().iter();
    own.map(|knob| (knob.id(), fresh.factory(knob.knob(), ratio)))
        .collect()
}

impl Wire for Physics {
    type Model = ModelPhysics;

    fn read(self, around: &Around<'_>) -> Result<ModelPhysics, Fault> {
        let own = field!(around, self.values, "values");
        check_values(&own, PhysicsKnob::described)?;
        self.animation.check(PhysicsKnob::described)?;
        let ratio = frame_ratio(around.project.settings().frame_size());
        let mut values = starts_of(role_in(&own), ratio);
        values.extend(own);
        let animation = field!(around, self.animation, "animation");
        let mut physics = ModelPhysics::restored(&values, animation, Vec::new());
        let grips: [Option<ModelGrip>; 2] = field!(around, self.grips, "grips");
        for (end, grip) in grips.into_iter().enumerate() {
            physics.set_grip(end, grip);
        }
        Ok(physics)
    }

    /// Ручки, у которых заводское зависит от роли и кадра, названы всегда: документ не хранит то, что совпало с общим
    /// заводским, а при чтении на пустое место встало бы заводское роли.
    fn write(model: &ModelPhysics) -> Self {
        let own = model.role().own_starts().iter();
        let own = own.filter_map(|knob| Some((knob.id(), model.constant(knob.id())?)));
        let mut values = model.values().clone();
        values.extend(own);
        Self {
            values: KnobValues::write(&values),
            animation: KnobTracks::write(model.keyframes()),
            named: model.named().iter().map(ClipRef::write).collect(),
            grips: Wire::write(model.grips()),
            sound: Wire::write(&model.sound()),
            on_keys: Wire::write(&model.on_keys()),
        }
    }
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
