//! Эффект «Ripples» глазами расчёта: где капает, какая вода и что её тревожит. Остальные эффекты рисуют себя сами, а этому
//! нужен общий мир физики.
use super::EffectInstance;
use crate::model::time::Time;
use property::{Id, KnobValue};

/// Имя эффекта в каталоге. Постоянное: по нему эффект узнают в файлах проектов.
const RIPPLES: &str = "ripples";

/// Ручка эффекта. Имена те же, что в его `effect.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RippleKnob {
    Place,
    Often,
    Size,
    Strength,
    Speed,
    Lasts,
    Wake,
    Banks,
    Edges,
    Shine,
    Rings,
    Uneven,
    WarmUp,
    Detail,
    Pattern,
    Mix,
}

impl RippleKnob {
    const fn name(self) -> &'static str {
        match self {
            Self::Place => "place",
            Self::Often => "often",
            Self::Size => "size",
            Self::Strength => "strength",
            Self::Speed => "speed",
            Self::Lasts => "lasts",
            Self::Wake => "wake",
            Self::Banks => "banks",
            Self::Edges => "edges",
            Self::Shine => "shine",
            Self::Rings => "rings",
            Self::Uneven => "uneven",
            Self::WarmUp => "warm_up",
            Self::Detail => "detail",
            Self::Pattern => "pattern",
            Self::Mix => "mix",
        }
    }

    pub fn id(self) -> Option<Id> {
        Id::new(self.name())
    }
}

/// Куда падают капли.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DropsFall {
    /// По всему кадру.
    Rain,
    /// В одну точку клипа.
    Drip,
    /// Никуда: воду тревожат только предметы.
    Nowhere,
}

/// Эффект, про который уже известно, что это рябь.
#[derive(Debug, Clone, Copy)]
pub struct Ripples<'a>(&'a EffectInstance);

impl EffectInstance {
    /// `None` — это другой эффект.
    pub fn ripples(&self) -> Option<Ripples<'_>> {
        let id = self.kind().catalog_id()?;
        (id.as_str() == RIPPLES).then_some(Ripples(self))
    }
}

impl Ripples<'_> {
    fn value(&self, knob: RippleKnob, at: Time) -> Option<KnobValue> {
        let value = self.0.value_at(knob.id()?, at);
        debug_assert!(value.is_some(), "у ряби нет ручки {}", knob.name());
        value
    }

    pub fn number(&self, knob: RippleKnob, at: Time) -> f32 {
        let value = self.value(knob, at);
        value.and_then(|value| value.number()).unwrap_or_default()
    }

    pub fn flag(&self, knob: RippleKnob) -> bool {
        matches!(self.value(knob, Time::ZERO), Some(KnobValue::Flag(true)))
    }

    /// Куда падает капель, от середины клипа.
    pub fn place(&self, at: Time) -> [f32; 2] {
        match self.value(RippleKnob::Place, at) {
            Some(KnobValue::Vector2(place)) => place,
            _ => [0.0; 2],
        }
    }

    pub fn falls(&self) -> DropsFall {
        let chosen = Id::new("falls").and_then(|id| self.0.value_at(id, Time::ZERO));
        match chosen {
            Some(KnobValue::Choice(id)) if id.as_str() == "drip" => DropsFall::Drip,
            Some(KnobValue::Choice(id)) if id.as_str() == "none" => DropsFall::Nowhere,
            _ => DropsFall::Rain,
        }
    }

    /// Меняется ли со временем то, как часто капает.
    pub fn has_steady_rain(&self) -> bool {
        !self.0.changes_over_time()
    }

    /// Сколько эффект уже идёт к началу клипа.
    pub const fn head_start(&self) -> Time {
        self.0.head_start()
    }
}
