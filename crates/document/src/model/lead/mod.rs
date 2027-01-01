//! Кто ведёт ручку: другая ручка или звук.
//!
//! Связь помнит просьбу: чьё значение брать, как его пересчитать и на сколько опоздать. Само
//! значение проект находит после каждой правки ([`crate::model::project::leads`]) и отдаёт связи,
//! поэтому спросить ручку можно, ничего не зная о чужих клипах.
mod formula;

use super::{
    ear::Ear,
    ids::ClipId,
    keyframe::{KeyframeParameter, TimeShift},
    mask::MaskVector,
    project::{Clip, leads::TiedKnob},
    time::Time,
};
use crate::model::inherit::inherits;
use crate::model::weight::{SharedPart, Weight, weighs};
use property::KnobValue;
use std::sync::Arc;

pub(in crate::model) use formula::part_of;
pub use formula::{CopyLane, FormulaLink, KeptKeys, KeptMotion, LeadFormula, PerCopy, kind_of};

/// Ручка любого клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KnobAddress {
    pub clip: ClipId,
    pub knob: KeyframeParameter,
}

essence::essence! {
    struct KnobAddress { clip, knob }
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
    /// Формула, в том числе от нескольких чужих ручек сразу.
    Formula(Box<LeadFormula>),
}

essence::essence! {
    enum LeadSource { Knob { pieces, delay }, Sound(part), Formula(part) }
}

/// Что делать со своим значением ручки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LeadWay {
    /// Ведущая решает всё.
    Instead,
    /// Движение ведущей прибавляется к своему значению: ручку по-прежнему можно крутить.
    OnTop,
}

essence::essence! {
    enum LeadWay { Instead, OnTop }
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

essence::essence! {
    enum LeadScale { Numbers { from, to }, Place { share }, Copy }
}

#[derive(Debug, Clone)]
pub struct Lead {
    pub source: LeadSource,
    pub way: LeadWay,
    pub scale: LeadScale,
    pub is_on: bool,
    /// Ведущие ручки, какими их нашёл проект, в порядке [`Lead::groups`]. Не часть документа: в файл не
    /// идут и при сравнении не считаются.
    tied: Vec<Arc<TiedKnob>>,
}

essence::essence! {
    struct Lead { source, way, scale, is_on, tied }
}

inherits!(Lead { source, way, scale, is_on, tied; });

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
            tied: Vec::new(),
        }
    }

    /// Формула решает сама: пересчёт и способ связи ей не нужны.
    pub fn by_formula(formula: LeadFormula) -> Self {
        let source = LeadSource::Formula(Box::new(formula));
        Self::new(source, LeadWay::Instead, LeadScale::Copy)
    }

    /// Куски единственной ведущей ручки. Пусто — ведёт звук или формула.
    pub fn pieces(&self) -> &[KnobAddress] {
        match &self.source {
            LeadSource::Knob { pieces, .. } => pieces,
            LeadSource::Sound(_) | LeadSource::Formula(_) => &[],
        }
    }

    /// Все ведущие ручки, каждая своими кусками. У формулы их столько, сколько в ней ссылок.
    pub fn groups(&self) -> impl Iterator<Item = &Vec<KnobAddress>> {
        let (own, links) = match &self.source {
            LeadSource::Knob { pieces, .. } => (Some(pieces), &[][..]),
            LeadSource::Sound(_) => (None, &[][..]),
            LeadSource::Formula(formula) => (None, formula.links()),
        };
        own.into_iter().chain(links.iter().map(|link| &link.pieces))
    }

    pub(in crate::model) fn groups_mut(&mut self) -> impl Iterator<Item = &mut Vec<KnobAddress>> {
        let (own, links) = match &mut self.source {
            LeadSource::Knob { pieces, .. } => (Some(pieces), &mut [][..]),
            LeadSource::Sound(_) => (None, &mut [][..]),
            LeadSource::Formula(formula) => (None, formula.links_mut()),
        };
        let links = links.iter_mut().map(|link| &mut link.pieces);
        own.into_iter().chain(links)
    }

    pub const fn formula(&self) -> Option<&LeadFormula> {
        match &self.source {
            LeadSource::Formula(formula) => Some(formula),
            LeadSource::Knob { .. } | LeadSource::Sound(_) => None,
        }
    }

    pub const fn ear(&self) -> Option<&Ear> {
        match &self.source {
            LeadSource::Sound(ear) => Some(ear),
            LeadSource::Knob { .. } | LeadSource::Formula(_) => None,
        }
    }

    pub(in crate::model) const fn ear_mut(&mut self) -> Option<&mut Ear> {
        match &mut self.source {
            LeadSource::Sound(ear) => Some(ear),
            LeadSource::Knob { .. } | LeadSource::Formula(_) => None,
        }
    }

    pub(in crate::model) fn tied(&self) -> &[Arc<TiedKnob>] {
        &self.tied
    }

    pub(in crate::model) fn tie(&mut self, knobs: Vec<TiedKnob>) {
        self.tied = knobs.into_iter().map(Arc::new).collect();
    }

    /// Меняет клипы найденных ведущих, у которых есть что менять. Остальные ведущие остаются общими с соседними снимками.
    pub(in crate::model) fn change_tied_clips(
        &mut self,
        has_work: impl Fn(&Clip) -> bool,
        change: impl Fn(&mut Clip),
    ) {
        for knob in &mut self.tied {
            if knob.clips().any(&has_work) {
                *knob = Arc::new(knob.with_clips(&change));
            }
        }
    }

    /// Знает ли связь, чему равна ручка. Ведущую, пропавшую ещё в файле, никто и не видел.
    pub(in crate::model) fn can_answer(&self) -> bool {
        self.ear().is_some() || self.tied.len() == self.groups().count()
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
        if let LeadSource::Formula(formula) = &self.source {
            let is_ready = self.is_on && self.can_answer();
            return is_ready.then(|| formula.shown(base, local, &self.tied))?;
        }
        match (self.led(local)?, self.way) {
            (Led::Value(value), _) | (Led::Number { value, .. }, LeadWay::Instead) => Some(value),
            (Led::Number { added, .. }, LeadWay::OnTop) => Some((base.number()? + added).into()),
            (Led::Place { place, .. }, LeadWay::Instead) => Some(place.into()),
            (Led::Place { added, .. }, LeadWay::OnTop) => Some(pair(base)?.plus(added).into()),
        }
    }

    /// Свой ли ответ у каждой копии клипа.
    pub fn differs_per_copy(&self) -> bool {
        self.formula().is_some_and(LeadFormula::differs_per_copy)
    }

    /// Формула, у которой каждая копия клипа получает свой ответ. `None` — у всех он один.
    pub(in crate::model) fn per_copy(
        &self,
        base: &KnobValue,
        moment: (Time, Time),
    ) -> Option<PerCopy> {
        let formula = self.formula().filter(|_| self.is_on && self.can_answer())?;
        formula.per_copy(base, moment, &self.tied)
    }

    /// Каким должно стать своё значение, чтобы на экране получилось `shown`. `None` — своё ничего
    /// не решает.
    pub fn own_for(&self, shown: &KnobValue, local: Time) -> Option<KnobValue> {
        if let LeadSource::Formula(formula) = &self.source {
            let is_ready = self.is_on && self.can_answer();
            // Выключенная формула ничего не меняет: своё значение и есть то, что видно.
            return if is_ready {
                formula.own_for(shown, local, &self.tied)
            } else {
                Some(shown.clone())
            };
        }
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
        if let LeadSource::Formula(formula) = &self.source {
            return self.is_on && formula.is_right() && !formula.uses_own();
        }
        self.is_on && (self.way == LeadWay::Instead || self.scale == LeadScale::Copy)
    }

    fn led(&self, local: Time) -> Option<Led> {
        if !self.is_on {
            return None;
        }
        let source: KnobValue = match &self.source {
            LeadSource::Knob { delay, .. } => {
                self.tied.first()?.value_at(delay.back_from(local))?
            }
            LeadSource::Sound(ear) => ear.level_at(local, 0).into(),
            LeadSource::Formula(_) => return None,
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
                let origin = self.tied.first().and_then(|tied| pair(&tied.origin()?));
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

weighs!(Lead {
    heap: [source, tied],
    lists: [],
    plain: [way, scale, is_on],
    shared: [],
});

impl Weight for LeadSource {
    fn heap(&self) -> usize {
        match self {
            Self::Knob { pieces, .. } => pieces.capacity() * size_of::<KnobAddress>(),
            Self::Sound(_) => 0,
            Self::Formula(formula) => formula.heap(),
        }
    }

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        if let Self::Formula(formula) = self {
            formula.note_shared(found);
        }
    }
}
