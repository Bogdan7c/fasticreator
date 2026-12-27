//! Сколько памяти занимают состояния документа, которые помнят. Общее у соседей в цепочке считают один раз.
//!
//! Цепочек две — шаги истории и версии, — а память у них одна ([`Memory`]): таблица цвета, которую держат обе, посчитана по
//! одному разу.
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
        memory.gain(&document.weight());
        Self {
            first: document.clone(),
            last: document.clone(),
            links: VecDeque::new(),
        }
    }

    #[cfg(test)]
    pub(super) const fn first(&self) -> &Project {
        &self.first
    }

    pub(super) fn push(&mut self, memory: &mut Memory, without: &Project, with: &Project) {
        let link = Link {
            approach: Step::between(&self.last, without),
            edit: Step::between(without, with),
        };
        memory.gain(&link.approach.brought);
        memory.gain(&link.edit.brought);
        self.links.push_back(link);
        self.last = with.clone();
    }

    /// Забывает самую старую правку: дальше помнят от документа `with`, который она оставила. Общее со следующей
    /// остаётся: его держит она.
    pub(super) fn pop_front(&mut self, memory: &mut Memory, with: &Project) {
        if let Some(oldest) = self.links.pop_front() {
            memory.lose(&oldest.approach.left);
            memory.lose(&oldest.edit.left);
            self.first = with.clone();
        }
    }

    /// Цепочки больше нет. Все её правки к этому времени забыты, и держит она одно состояние.
    pub(super) fn release(self, memory: &mut Memory) {
        debug_assert!(self.links.is_empty(), "сперва забывают правки");
        memory.lose(&self.first.weight());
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
            approach: Step::between(before, without),
            edit: Step::between(without, with),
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
        let approach = Step::between(before, without);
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
