//! Та же самая служба, но её работу держат посередине: за это время проверка меняет мир.
//!
//! Держат у самого исполнителя, вокруг [`Craft::make`], поэтому ни службе, ни образцу знать об этом не надо, и новая служба встаёт сюда сама. Без просьбы она здесь за дело не берётся:
//! проверяют ту работу, которую заказали.
use super::super::{
    craft::{Asking, Craft, Described, Inputs, Made, Ordered, Replaced, Telling, Wanted, Yields},
    fake::Gate,
    proof::Trial,
    service::{Of, Service},
    standing::Situation,
    tools::Memory,
    underway::Underway,
};
use crate::model::{knowledge::Knowledge, project::Project};
use kernel::{Over, Reading, ReadingAsked};
use protocol::{JobId, Refusal, VariantId};
use std::sync::{Arc, Mutex, PoisonError};

/// Где именно стоит работа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// За неё уже взялись, а считать ещё не начали: всё, что она знает, снято в миг просьбы.
    Begun,
    /// Всё посчитано и готово, но ещё не сдано: позади последнее ожидание самой службы.
    Ready,
}

/// Ворота одной работы и счёт всех. Копия — те же самые.
#[derive(Clone)]
pub struct Halt(Arc<Standing>);

struct Standing {
    at: Moment,
    gate: Gate,
    /// За какие заказанные работы брались, по порядку.
    made: Mutex<Vec<JobId>>,
}

impl Halt {
    pub fn at(at: Moment) -> Self {
        Self(Arc::new(Standing {
            at,
            gate: Gate::default(),
            made: Mutex::default(),
        }))
    }

    /// Ждёт, пока работа встанет.
    pub fn wait_for_work(&self) {
        self.0.gate.wait_for_work();
    }

    /// Отпускает её. Следующие уже не стоят.
    pub fn open(&self) {
        self.0.gate.open();
    }

    /// Работы, за которые брались. Одна и та же дважды — её исполнили дважды.
    pub fn made(&self) -> Vec<JobId> {
        let made = self.0.made.lock();
        made.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn stands(&self, at: Moment) {
        if self.0.at == at {
            self.0.gate.pass();
        }
    }
}

/// Ставит службу к воротам.
pub(in crate::session::works) type Halting = Box<dyn Fn(&Halt) -> Arc<dyn Service> + Send + Sync>;

pub(in crate::session::works) fn halting<Own: Craft>(own: &Arc<Of<Own>>) -> Halting {
    let own = Arc::clone(own);
    Box::new(move |halt| {
        Arc::new(Of(Halted {
            own: Arc::clone(&own),
            halt: halt.clone(),
        }))
    })
}

/// Служба `own` с воротами. Новый метод [`Craft`] с умолчанием обязан появиться и здесь: иначе держали бы уже не ту службу. За этим смотрит проверка внизу.
struct Halted<Own> {
    own: Arc<Of<Own>>,
    halt: Halt,
}

impl<Own: Craft> Craft for Halted<Own> {
    type Input = Own::Input;
    type Errand = Own::Errand;

    fn described(&self) -> Described {
        self.own.0.described()
    }

    fn variant_of(&self, input: &Self::Input) -> Option<VariantId> {
        self.own.0.variant_of(input)
    }

    fn marked_when_over(&self, errand: &Self::Errand) -> Option<Over> {
        self.own.0.marked_when_over(errand)
    }

    fn order(
        &self,
        input: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<Ordered<Self::Errand>, Refusal> {
        self.own.0.order(input, asking)
    }

    fn yields(&self) -> Yields<Self::Input> {
        self.own.0.yields()
    }

    /// Сама за дело не берётся: своя работа, пришедшая рядом с заказанной, смешала бы счёт правок и шагов отмены.
    fn wanted<'a>(&'a self, _: &Situation<'a>) -> Vec<Wanted<'a, Self::Errand>> {
        Vec::new()
    }

    fn will_not_retry(&self, key: &str, memory: &Memory, why: &Refusal) {
        self.own.0.will_not_retry(key, memory, why);
    }

    fn inputs(&self, errand: &Self::Errand, document: &Project, knowledge: &Knowledge) -> Inputs {
        self.own.0.inputs(errand, document, knowledge)
    }

    fn replaces(
        &self,
        errand: &Self::Errand,
        document: &Project,
        knowledge: &Knowledge,
    ) -> Vec<Replaced> {
        self.own.0.replaces(errand, document, knowledge)
    }

    fn replaced_at_first(&self, errand: &Self::Errand) -> Option<Vec<Replaced>> {
        self.own.0.replaced_at_first(errand)
    }

    fn keeps(
        &self,
        errand: &Self::Errand,
        document: &Project,
        knowledge: &Knowledge,
    ) -> Option<u64> {
        self.own.0.keeps(errand, document, knowledge)
    }

    fn make(&self, errand: &Self::Errand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let made = self.halt.0.made.lock();
        made.unwrap_or_else(PoisonError::into_inner)
            .push(underway.job());
        self.halt.stands(Moment::Begun);
        let made = self.own.0.make(errand, underway);
        self.halt.stands(Moment::Ready);
        made
    }

    fn readings(&self) -> Vec<Telling> {
        self.own.0.readings()
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        self.own.0.read(asked, memory)
    }

    fn trial(&self) -> Trial {
        self.own.0.trial()
    }
}

/// Метод с умолчанием, о котором забыли здесь, молча подменил бы службу другой.
#[test]
fn every_method_is_handed_on() {
    let (craft, own) = (include_str!("../craft.rs"), include_str!("halted.rs"));
    let (_, methods) = craft.split_once("pub trait Craft").unwrap();
    let (methods, _) = methods.split_once("\n}").unwrap();
    let methods = methods
        .lines()
        .filter_map(|line| line.strip_prefix("    fn "));
    let names = methods.map(|line| line.split(['(', '<']).next().unwrap());
    let names: Vec<_> = names.filter(|name| *name != "wanted").collect();
    assert!(names.len() > 8, "{names:?}");
    for name in names {
        let call = format!("self.own.0.{name}(");
        assert!(own.contains(&call), "`{name}` не передан службе");
    }
}
