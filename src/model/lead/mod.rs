//! Кто ведёт ручку: другая ручка или звук.
//!
//! Связь помнит просьбу: чьё значение брать, как его пересчитать и на сколько опоздать. Само
//! значение проект находит после каждой правки ([`crate::model::project::leads`]) и отдаёт связи,
//! поэтому спросить ручку можно, ничего не зная о чужих клипах.
use super::{
    ear::Ear,
    ids::ClipId,
    keyframe::{KeyframeParameter, TimeShift},
    mask::MaskVector,
    project::leads::TiedKnob,
    time::Time,
};
use property::KnobValue;
use std::sync::Arc;

/// Ручка любого клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KnobAddress {
    pub clip: ClipId,
    pub knob: KeyframeParameter,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LeadSource {
    Knob {
        /// Ведущая ручка. Клип с ней могли разрезать: тогда здесь все его куски, и движение на
        /// разрезе не обрывается.
        pieces: Vec<KnobAddress>,
        /// Насколько эта ручка отстаёт от ведущей. Отрицательное — опережает.
        delay: TimeShift,
    },
    /// Громкость звука: от нуля до единицы.
    Sound(Ear),
}

/// Что делать со своим значением ручки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeadWay {
    /// Ведущая решает всё.
    Instead,
    /// Движение ведущей прибавляется к своему значению: ручку по-прежнему можно крутить.
    OnTop,
}

impl LeadWay {
    pub const ALL: [Self; 2] = [Self::Instead, Self::OnTop];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Instead => "Instead",
            Self::OnTop => "On top",
        }
    }
}

/// Как значение ведущей становится значением этой ручки.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LeadScale {
    /// Пока ведущая идёт от `from[0]` к `from[1]`, эта идёт от `to[0]` к `to[1]`. Дальше — с той же
    /// скоростью, до своего предела. Единицы у ручек могут быть разными.
    Numbers { from: [f32; 2], to: [f32; 2] },
    /// Место в кадре: какая доля чужого пути, в процентах.
    Place { share: f32 },
    /// То же значение: цвет, вариант, переключатель.
    Copy,
}

#[derive(Debug, Clone)]
pub struct Lead {
    pub source: LeadSource,
    pub way: LeadWay,
    pub scale: LeadScale,
    pub is_on: bool,
    /// Ведущая ручка, какой её нашёл проект. Не часть документа: в файл не идёт и при сравнении
    /// не считается.
    tied: Option<Arc<TiedKnob>>,
}

/// Одинаковы просьбы. Одинаково ли они сейчас ведут, решает [`Lead::leads_like`].
impl PartialEq for Lead {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
            && self.way == other.way
            && self.scale == other.scale
            && self.is_on == other.is_on
    }
}

impl Lead {
    pub const fn new(source: LeadSource, way: LeadWay, scale: LeadScale) -> Self {
        Self {
            source,
            way,
            scale,
            is_on: true,
            tied: None,
        }
    }

    /// Куски ведущей ручки. Пусто — ведёт звук.
    pub fn pieces(&self) -> &[KnobAddress] {
        match &self.source {
            LeadSource::Knob { pieces, .. } => pieces,
            LeadSource::Sound(_) => &[],
        }
    }

    pub const fn ear(&self) -> Option<&Ear> {
        match &self.source {
            LeadSource::Sound(ear) => Some(ear),
            LeadSource::Knob { .. } => None,
        }
    }

    pub(in crate::model) const fn ear_mut(&mut self) -> Option<&mut Ear> {
        match &mut self.source {
            LeadSource::Sound(ear) => Some(ear),
            LeadSource::Knob { .. } => None,
        }
    }

    pub(in crate::model) const fn tied(&self) -> Option<&Arc<TiedKnob>> {
        self.tied.as_ref()
    }

    pub(in crate::model) fn tie(&mut self, knob: Option<TiedKnob>) {
        self.tied = knob.map(Arc::new);
    }

    /// Ведут ли обе связи одинаково: и просят, и видят одно.
    pub fn leads_like(&self, other: &Self) -> bool {
        self == other
            && self.tied == other.tied
            && match (self.ear(), other.ear()) {
                (Some(one), Some(another)) => one.hears_like(another),
                _ => true,
            }
    }

    /// Чему равна ручка в момент `local` от начала клипа, если своё её значение — `base`. `None` —
    /// связь выключена или вести нечем.
    pub fn shown(&self, base: &KnobValue, local: Time) -> Option<KnobValue> {
        match (self.led(local)?, self.way) {
            (Led::Value(value), _) | (Led::Number { value, .. }, LeadWay::Instead) => Some(value),
            (Led::Number { added, .. }, LeadWay::OnTop) => Some((base.number()? + added).into()),
            (Led::Place { place, .. }, LeadWay::Instead) => Some(place.into()),
            (Led::Place { added, .. }, LeadWay::OnTop) => Some(pair(base)?.plus(added).into()),
        }
    }

    /// Каким должно стать своё значение, чтобы на экране получилось `shown`. `None` — своё ничего
    /// не решает.
    pub fn own_for(&self, shown: &KnobValue, local: Time) -> Option<KnobValue> {
        let Some(led) = self.led(local) else {
            return Some(shown.clone());
        };
        match (led, self.way) {
            (Led::Value(_), _) | (_, LeadWay::Instead) => None,
            (Led::Number { added, .. }, LeadWay::OnTop) => Some((shown.number()? - added).into()),
            (Led::Place { added, .. }, LeadWay::OnTop) => Some(pair(shown)?.minus(added).into()),
        }
    }

    /// Решает ли ведущая всё сама: крутить ручку тогда незачем.
    pub fn decides(&self) -> bool {
        self.is_on && (self.way == LeadWay::Instead || self.scale == LeadScale::Copy)
    }

    fn led(&self, local: Time) -> Option<Led> {
        if !self.is_on {
            return None;
        }
        let source: KnobValue = match &self.source {
            LeadSource::Knob { delay, .. } => {
                self.tied.as_ref()?.value_at(delay.back_from(local))?
            }
            LeadSource::Sound(ear) => ear.level_at(local, 0).into(),
        };
        Some(match self.scale {
            LeadScale::Copy => Led::Value(source),
            LeadScale::Numbers { from, to } => {
                let way = from[1] - from[0];
                // Ведущей некуда идти: ручка стоит в начале своего хода.
                let share = if way == 0.0 {
                    0.0
                } else {
                    (source.number()? - from[0]) / way
                };
                let added = share * (to[1] - to[0]);
                Led::Number {
                    value: (to[0] + added).into(),
                    added,
                }
            }
            LeadScale::Place { share } => {
                let share = share / 100.0;
                let place = pair(&source)?;
                let origin = self.tied.as_ref().and_then(|tied| pair(&tied.origin()?));
                let origin = origin.unwrap_or(place);
                let part = |place: MaskVector| MaskVector::new(place.x * share, place.y * share);
                Led::Place {
                    place: part(place),
                    added: part(place.minus(origin)),
                }
            }
        })
    }
}

/// Что говорит ведущая прямо сейчас: значение целиком и то, что прибавить к своему.
enum Led {
    Value(KnobValue),
    Number {
        value: KnobValue,
        added: f32,
    },
    Place {
        place: MaskVector,
        added: MaskVector,
    },
}

fn pair(value: &KnobValue) -> Option<MaskVector> {
    let &[x, y] = value.vector()? else {
        return None;
    };
    Some(MaskVector::new(x, y))
}
