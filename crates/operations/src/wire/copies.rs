//! Копии клипа.
use super::{
    Around, Wire, field,
    ids::ClipRef,
    knobs::{KnobValues, check_values, values_of},
    tracks::KnobTracks,
};
use crate::fault::Fault;
use document::model::copies::{Copies as ModelCopies, CopiesKnob};
use property::{Id, Knob};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Номер булавки, зоны или силы внутри клипа и число в её подписи. Номер выдаёт проект, поэтому во входе его не бывает:
/// булавку, зону и силу заводят `pin.add`, `copies.add_zone` и `particles.add_force`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Mark {
    /// Из номера складываются имена ручек: «zone-1-x», «force-1-strength».
    #[schemars(range(min = 1))]
    pub number: u64,
    /// Под каким числом её видит человек.
    pub label: u64,
}

/// Копии клипа вместе с ключами их ручек.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Copies {
    pub values: KnobValues,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub animation: KnobTracks,
    /// Клип с фигурой, по которой стоят копии; разрезанный — всеми кусками. Ставит его `copies.set_guide`.
    #[serde(skip_serializing_if = "Vec::is_empty", skip_deserializing)]
    pub guide: Vec<ClipRef>,
    #[serde(skip_serializing_if = "Vec::is_empty", skip_deserializing)]
    pub zones: Vec<Mark>,
}

fn described(id: Id) -> Option<&'static Knob> {
    CopiesKnob::all().iter().find(|knob| knob.id() == id)
}

impl Wire for Copies {
    type Model = ModelCopies;

    fn read(self, around: &Around<'_>) -> Result<ModelCopies, Fault> {
        let values = field!(around, self.values, "values");
        check_values(&values, described)?;
        self.animation.check(described)?;
        let animation = field!(around, self.animation, "animation");
        Ok(ModelCopies::restored(&values, animation, Vec::new(), []))
    }

    /// Промежутки, радиус и сетку новым копиям подбирают по самому клипу. Поэтому названо всё, даже то, что стоит как
    /// обычно: иначе при чтении на его место встало бы подобранное заново.
    fn write(model: &ModelCopies) -> Self {
        let zones = model.labelled_zones().map(|(zone, label)| Mark {
            number: zone.value(),
            label,
        });
        let own = values_of(CopiesKnob::all(), |knob| model.constant(knob));
        let mut values = model.values().clone();
        values.extend(own);
        Self {
            values: KnobValues::write(&values),
            animation: KnobTracks::write(model.keyframes()),
            guide: model.guide().iter().map(ClipRef::write).collect(),
            zones: zones.collect(),
        }
    }
}
