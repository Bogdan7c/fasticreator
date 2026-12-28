//! Сколько памяти занимают состояния документа, которые помнят. Общее у соседей в цепочке считают один раз.
//!
//! Цепочек две — шаги истории и версии, — а память у них одна ([`Memory`]): таблица цвета, которую держат обе, посчитана по
//! одному разу.
//!
//! Взвешивание обходит документ. Пока документ за замком, это делают заранее и снаружи ([`Measured`], [`Weighed`]), а сюда
//! приносят готовое. Чего не принесли, взвесят на месте: итог от этого не меняется.
use crate::model::{
    project::Project,
    weight::{Own, SharedPart},
};
use std::collections::{HashMap, VecDeque};

/// То, чего у предыдущего состояния нет, и то, чего нет уже у этого.
#[derive(Debug, Clone, Default)]
struct Step {
    brought: Own,
    left: Own,
}

impl Step {
    /// Сколько байтов принесла эта перемена сама и вместе с тем, что она держит под общим указателем.
    fn bytes(&self) -> usize {
        let parts = self.brought.parts.iter().map(|part| part.bytes);
        self.brought.bytes + parts.sum::<usize>()
    }

    fn between(before: &Project, after: &Project) -> Self {
        if before.is_same(after) {
            return Self::default();
        }
        Self {
            brought: after.weight_apart(before),
            left: before.weight_apart(after),
        }
    }
}

/// Перемены, взвешенные до выпуска версии: чем один снимок отличается по весу от другого.
#[derive(Debug, Clone, Default)]
pub(super) struct Measured(Vec<Between>);

#[derive(Debug, Clone)]
struct Between {
    from: Project,
    to: Project,
    step: Step,
}

impl Measured {
    /// Взвешивает переход, который понадобится цепочке.
    #[must_use]
    pub(super) fn with(mut self, from: &Project, to: &Project) -> Self {
        if !from.is_same(to) && self.find(from, to).is_none() {
            self.0.push(Between {
                from: from.clone(),
                to: to.clone(),
                step: Step::between(from, to),
            });
        }
        self
    }

    fn find(&self, from: &Project, to: &Project) -> Option<&Step> {
        let mut known = self.0.iter();
        let known = known.find(|one| one.from.is_same(from) && one.to.is_same(to));
        known.map(|one| &one.step)
    }
}

/// Документ и его полный вес: с него цепочка начинается и им же кончается.
#[derive(Debug, Clone)]
pub(super) struct Weighed {
    document: Project,
    own: Own,
}

impl Weighed {
    pub(super) fn of(document: Project) -> Self {
        Self {
            own: document.weight(),
            document,
        }
    }
}

/// Правка в цепочке: документ без неё и с нею. У единственного автора «без неё» — это и есть «с прошлой», и переход
/// между ними не весит ничего.
#[derive(Debug, Clone, Default)]
struct Link {
    /// От прошлой правки к документу без этой.
    approach: Step,
    /// От документа без неё к документу с нею.
    edit: Step,
}

/// Цепочка состояний: первое и то, что принесло каждое следующее.
#[derive(Debug)]
pub(super) struct Weights {
    first: Project,
    /// Посчитан ли уже вес первого. Цепочку, которую завели под замком, взвешивают позже, а до тех пор из неё ничего не
    /// выбрасывают.
    is_weighed: bool,
    /// Документ с последней правкой.
    last: Project,
    links: VecDeque<Link>,
}

/// Соседи звена, которое меняют: документ с прошлой правкой и документ без следующей.
pub(super) struct Neighbours<'a> {
    pub(super) before: Option<&'a Project>,
    pub(super) after: Option<&'a Project>,
}

impl Weights {
    pub(super) fn of(document: &Project, memory: &mut Memory) -> Self {
        let mut weights = Self::unweighed(document);
        weights.weigh(memory, &Weighed::of(document.clone()));
        weights
    }

    /// Цепочка, вес начала которой назовут позже: [`Self::weigh`].
    pub(super) fn unweighed(document: &Project) -> Self {
        Self {
            first: document.clone(),
            is_weighed: false,
            last: document.clone(),
            links: VecDeque::new(),
        }
    }

    /// Начало, если его ещё предстоит взвесить.
    pub(super) const fn waiting_for_weight(&self) -> Option<&Project> {
        if self.is_weighed {
            None
        } else {
            Some(&self.first)
        }
    }

    pub(super) fn weigh(&mut self, memory: &mut Memory, first: &Weighed) {
        if !self.is_weighed && self.first.is_same(&first.document) {
            memory.gain(&first.own);
            self.is_weighed = true;
        }
    }

    pub(super) const fn first(&self) -> &Project {
        &self.first
    }

    /// Документ, на котором цепочка кончается.
    pub(super) const fn last(&self) -> &Project {
        &self.last
    }

    pub(super) fn push(&mut self, memory: &mut Memory, without: &Project, with: &Project) {
        let link = Link {
            approach: memory.step(&self.last, without),
            edit: memory.step(without, with),
        };
        memory.gain(&link.approach.brought);
        memory.gain(&link.edit.brought);
        self.links.push_back(link);
        self.last = with.clone();
    }

    /// Забывает самую старую правку: дальше помнят от документа `with`, который она оставила. Общее со следующей
    /// остаётся: его держит она.
    pub(super) fn pop_front(&mut self, memory: &mut Memory, with: &Project) {
        debug_assert!(self.is_weighed, "сперва взвешивают начало");
        if let Some(oldest) = self.links.pop_front() {
            memory.lose(&oldest.approach.left);
            memory.lose(&oldest.edit.left);
            self.first = with.clone();
        }
    }

    /// Цепочки больше нет. Все её правки к этому времени забыты, и держит она одно состояние.
    pub(super) fn release(self, memory: &mut Memory, first: &Weighed) {
        debug_assert!(self.links.is_empty(), "сперва забывают правки");
        debug_assert!(self.first.is_same(&first.document), "взвесили не её");
        if self.is_weighed {
            memory.lose(&first.own);
        }
    }

    /// Правка `at` теперь переводит `without` в `with`.
    pub(super) fn replace(
        &mut self,
        memory: &mut Memory,
        at: usize,
        [without, with]: [&Project; 2],
        neighbours: &Neighbours<'_>,
    ) {
        let before = neighbours.before.unwrap_or(&self.first);
        let link = Link {
            approach: memory.step(before, without),
            edit: memory.step(without, with),
        };
        memory.gain(&link.approach.brought);
        memory.gain(&link.edit.brought);
        if let Some(known) = self.links.get_mut(at) {
            let was = std::mem::replace(known, link);
            memory.lose(&was.approach.brought);
            memory.lose(&was.edit.brought);
        }
        self.approach_again(memory, at + 1, with, neighbours.after);
        if at + 1 == self.links.len() {
            self.last = with.clone();
        }
    }

    /// Выбрасывает правку `at` из середины: соседи становятся рядом.
    pub(super) fn remove(&mut self, memory: &mut Memory, at: usize, neighbours: &Neighbours<'_>) {
        let before = neighbours.before.unwrap_or(&self.first).clone();
        if let Some(gone) = self.links.remove(at) {
            memory.lose(&gone.approach.brought);
            memory.lose(&gone.edit.brought);
        }
        self.approach_again(memory, at, &before, neighbours.after);
        if at == self.links.len() {
            self.last = before;
        }
    }

    fn approach_again(
        &mut self,
        memory: &mut Memory,
        at: usize,
        before: &Project,
        without: Option<&Project>,
    ) {
        let Some((link, without)) = self.links.get_mut(at).zip(without) else {
            return;
        };
        let approach = memory.step(before, without);
        memory.gain(&approach.brought);
        let was = std::mem::replace(&mut link.approach, approach);
        memory.lose(&was.brought);
    }

    /// Сколько байтов принесла каждая правка.
    pub(super) fn brought(&self) -> impl Iterator<Item = usize> {
        self.links.iter().map(|link| link.edit.bytes())
    }
}

/// Память, которую держат все цепочки вместе.
#[derive(Debug, Default)]
pub(super) struct Memory {
    /// Клип, который ушёл и вернулся через запись прежним, посчитан дважды: точный учёт обходил бы всю историю на каждую
    /// правку. По той же причине дважды посчитан и сам клип, который держат обе цепочки. Тяжёлое под общими указателями
    /// посчитано по одному разу.
    bytes: usize,
    /// Общие части по адресам.
    parts: HashMap<usize, HeldPart>,
    /// Взвешенное заранее для той версии, которую сейчас выпускают.
    measured: Measured,
}

#[derive(Debug, Clone, Copy)]
struct HeldPart {
    /// Сколько раз часть появлялась в списке состояний: между появлениями её могло и не быть.
    times: usize,
    bytes: usize,
}

impl Memory {
    pub(super) const fn bytes(&self) -> usize {
        self.bytes
    }

    /// Приносит взвешенное заранее. Отдаёт прежнее: снимки в нём выбрасывают там, где это никого не задержит.
    pub(super) fn expect(&mut self, measured: Measured) -> Measured {
        std::mem::replace(&mut self.measured, measured)
    }

    fn step(&self, from: &Project, to: &Project) -> Step {
        if from.is_same(to) {
            return Step::default();
        }
        let known = self.measured.find(from, to).cloned();
        known.unwrap_or_else(|| Step::between(from, to))
    }

    fn gain(&mut self, own: &Own) {
        self.bytes += own.bytes;
        for SharedPart { address, bytes } in own.parts.iter().copied() {
            let part = self.parts.entry(address).or_insert_with(|| {
                self.bytes += bytes;
                HeldPart { times: 0, bytes }
            });
            part.times += 1;
        }
    }

    fn lose(&mut self, own: &Own) {
        self.bytes -= own.bytes;
        for part in &own.parts {
            let Some(held) = self.parts.get_mut(&part.address) else {
                continue;
            };
            held.times -= 1;
            if held.times == 0 {
                self.bytes -= held.bytes;
                self.parts.remove(&part.address);
            }
        }
    }
}
