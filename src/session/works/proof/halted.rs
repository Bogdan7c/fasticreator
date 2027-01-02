//! Та же самая служба, но её работу держат посередине: за это время проверка меняет мир.
//!
//! Держат у самого исполнителя, вокруг [`Craft::make`], на каждом его обращении к [`Underway`] и у последнего слова перед необратимым шагом, поэтому службе знать об этом не надо, и новая встаёт сюда
//! сама. Без просьбы она здесь за дело не берётся, если её об этом не попросили ([`Halt::lets_it_begin`]): проверяют ту работу, которую заказали.
//!
//! У тех же ворот исполнитель может и упасть ([`Halt::breaks`]).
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
use std::{
    cell::Cell,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

/// Где именно стоит работа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// За неё уже взялись, а считать ещё не начали: всё, что она знает, снято в миг просьбы.
    Begun,
    /// Служба обратилась к [`Underway`] в который-то раз, считая с единицы: дело в разгаре.
    Step(usize),
    /// В который-то раз прозвучало последнее слово: диск ответил на всё, и дальше сам необратимый шаг.
    LastWord(usize),
    /// Всё посчитано и готово, но ещё не сдано: позади последнее ожидание самой службы.
    Ready,
    /// Готовое отдают ядру. Его решение последнее: принять или нет.
    HandIn,
    /// Нигде: такую работу никто не держит.
    Nowhere,
}

/// Мимо чего проходит исполнитель.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passing {
    Step,
    LastWord,
    HandIn,
}

/// Ворота одной работы и счёт всех. Копия — те же самые.
#[derive(Clone)]
pub struct Halt(Arc<Standing>);

struct Standing {
    at: Moment,
    gate: Gate,
    /// За какие заказанные работы брались, по порядку.
    made: Mutex<Vec<JobId>>,
    steps: AtomicUsize,
    last_words: AtomicUsize,
    is_handed_in: AtomicBool,
    /// Берётся ли она за дело и сама.
    takes_itself: AtomicBool,
    /// Спросили ли её, чего ей не хватает, и ответила ли она сама, а не умолчание.
    is_asked: AtomicBool,
    has_own: AtomicBool,
    /// Упадёт ли исполнитель у ворот.
    is_broken: AtomicBool,
}

impl Halt {
    pub fn at(at: Moment) -> Self {
        Self(Arc::new(Standing {
            at,
            gate: Gate::default(),
            made: Mutex::default(),
            steps: AtomicUsize::new(0),
            last_words: AtomicUsize::new(0),
            is_handed_in: AtomicBool::new(false),
            takes_itself: AtomicBool::new(false),
            is_asked: AtomicBool::new(false),
            has_own: AtomicBool::new(false),
            is_broken: AtomicBool::new(false),
        }))
    }

    /// Стоит ли уже работа.
    pub fn is_reached(&self) -> bool {
        self.0.gate.is_reached()
    }

    /// Отныне служба берётся за дело и сама, как в программе.
    pub fn lets_it_begin(&self) {
        self.0.takes_itself.store(true, Ordering::SeqCst);
    }

    /// Отпускает её. Следующие уже не стоят.
    pub fn open(&self) {
        self.0.gate.open();
    }

    /// Бывает ли, что эта служба берётся за дело сама. `None` — её об этом ещё не спрашивали.
    pub fn begins_itself(&self) -> Option<bool> {
        let is_asked = self.0.is_asked.load(Ordering::SeqCst);
        is_asked.then(|| self.0.has_own.load(Ordering::SeqCst))
    }

    /// Тот, кто стоит у ворот, упадёт, как только их откроют. И всякий, кто придёт сюда после.
    pub fn breaks(&self) {
        self.0.is_broken.store(true, Ordering::SeqCst);
    }

    /// Сколько раз служба обращалась к первой своей работе.
    pub fn steps(&self) -> usize {
        self.0.steps.load(Ordering::SeqCst)
    }

    /// Сколько раз спрашивали последнее слово.
    pub fn last_words(&self) -> usize {
        self.0.last_words.load(Ordering::SeqCst)
    }

    /// Отдавали ли ядру готовое.
    pub fn is_handed_in(&self) -> bool {
        self.0.is_handed_in.load(Ordering::SeqCst)
    }

    /// Работы, за которые брались. Одна и та же дважды — её исполнили дважды.
    pub fn made(&self) -> Vec<JobId> {
        let made = self.0.made.lock();
        made.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn stands(&self, at: Moment) {
        if self.0.at != at {
            return;
        }
        self.0.gate.pass();
        assert!(!self.0.is_broken.load(Ordering::SeqCst), "{FALL}");
    }

    /// Обращения считают только у первой работы. Без просьбы служба берётся за дела подряд, и место с тем же номером нашлось бы у соседнего, а смотрят здесь за этим.
    fn sees(&self, passing: Passing, job: JobId) {
        let counted = |count: &AtomicUsize| count.fetch_add(1, Ordering::SeqCst) + 1;
        self.stands(match passing {
            Passing::Step if self.made().first() != Some(&job) => return,
            Passing::Step => Moment::Step(counted(&self.0.steps)),
            Passing::LastWord => Moment::LastWord(counted(&self.0.last_words)),
            Passing::HandIn => {
                self.0.is_handed_in.store(true, Ordering::SeqCst);
                Moment::HandIn
            }
        });
    }
}

thread_local! {
    /// Ответило ли за службу умолчание [`Craft::wanted`].
    static IS_ANSWERED_BY_DEFAULT: Cell<bool> = const { Cell::new(false) };
}

/// Зовёт умолчание [`Craft::wanted`]: своего у службы нет, и сама она за дело не берётся никогда.
pub fn never_begins_itself() {
    IS_ANSWERED_BY_DEFAULT.set(true);
}

/// Слова паники, которую устроила проверка: в потоке ошибок их отличают от настоящей.
const FALL: &str = "исполнитель упал: так задумала проверка";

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

    /// Сама за дело берётся, только если об этом проверка: своя работа, пришедшая рядом с заказанной, смешала бы счёт правок и шагов отмены.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, Self::Errand>> {
        match self.halt.0.takes_itself.load(Ordering::SeqCst) {
            true => {
                IS_ANSWERED_BY_DEFAULT.set(false);
                let wanted = self.own.0.wanted(now);
                let has_own = !IS_ANSWERED_BY_DEFAULT.get();
                self.halt.0.has_own.store(has_own, Ordering::SeqCst);
                self.halt.0.is_asked.store(true, Ordering::SeqCst);
                wanted
            }
            false => Vec::new(),
        }
    }

    fn passes(&self, passing: Passing, job: JobId) {
        self.halt.sees(passing, job);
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
    // Об этом спрашивают сами ворота, и у службы своего ответа нет.
    let names: Vec<_> = names.filter(|name| *name != "passes").collect();
    assert!(names.len() > 8, "{names:?}");
    for name in names {
        let call = format!("self.own.0.{name}(");
        assert!(own.contains(&call), "`{name}` не передан службе");
    }
}
