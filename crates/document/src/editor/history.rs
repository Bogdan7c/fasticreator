//! История правок документа: кто что сделал, что из этого отменено и граница памяти.
//!
//! Запись истории держит документ без правки и документ с нею — снимками целиком, а не обратными командами. Соседние
//! снимки держат неизменённое вместе, поэтому запись стоит столько, сколько весит сама правка. Историю ограничивают и число
//! состояний, и их общая память: самые старые забываются, свежие остаются. Число у каждого автора своё: сценарий, который
//! правит без остановки, не отнимает у человека его Ctrl+Z.
//!
//! История одна на всех, по порядку публикации, а Undo у каждого свой: он обращает последнюю правку этого автора. Пока
//! правит один, снимки соседних записей совпадают, и отмена подставляет готовый документ — ровно такой, каким он был, вместе
//! с номерами и порядком. Когда после правки документ менял кто-то ещё, отмена становится слиянием
//! ([`HistoryStep::prepare`](super::HistoryStep::prepare)).
//!
//! Пока открыт жест, документ на экране уходит вперёд, а история стоит на месте: именно поэтому отмена жеста возвращает
//! состояние до его начала и не трогает записи.
use super::{
    author::{Author, Operation, Signature},
    conflict::{Conflict, Contested, note_latest},
    outcome::{CommandOutcome, DocumentChange, DocumentRevision},
    reverting::Unwanted,
    versions::Version,
    weights::{Measured, Memory, Neighbours, Weights},
};
use crate::model::{
    dispute::Claims,
    project::{Place, Project},
};
use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroUsize,
    sync::{Arc, OnceLock},
};

/// Сколько состояний держит история по умолчанию.
pub const HISTORY_CAPACITY: usize = 200;

/// Сколько памяти история занимает самое большее, если не сказано иначе. Обычной истории хватает сотой доли:
/// предел нужен правкам, которые каждый раз меняют много, — большим таблицам и длинной обводке предметов.
const HISTORY_BYTES: usize = 1 << 30;

/// Последнюю правку каждого автора можно отменить, сколько бы памяти она ни заняла.
const LEAST_STEPS: usize = 1;

/// Сколько истории держать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryLimits {
    /// Состояний вместе с нынешним, у каждого автора свои. Столько же помнят и версий документа, когда авторов несколько.
    pub states: NonZeroUsize,
    /// Памяти на всё прошлое вместе: шаги всех авторов и версии. То, что состояния делят между собой, считается один раз.
    pub bytes: usize,
}

impl Default for HistoryLimits {
    fn default() -> Self {
        Self {
            states: NonZeroUsize::new(HISTORY_CAPACITY).unwrap_or(NonZeroUsize::MIN),
            bytes: HISTORY_BYTES,
        }
    }
}

/// Сколько места история занимает сейчас.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistorySize {
    pub states: usize,
    pub bytes: usize,
}

/// Стоит ли правка в документе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Done,
    Undone,
    /// Повторить её уже нельзя: автор правил дальше. Из списка её уберут, когда дойдут руки.
    Gone,
}

/// Документ без правки и с нею.
#[derive(Debug, Clone)]
pub(super) struct Pair {
    pub(super) without: Project,
    pub(super) with: Project,
}

impl Pair {
    /// Откуда и куда ведёт шаг в эту сторону: назад — от документа с правкой к документу без неё.
    const fn ends(&self, direction: Direction) -> [&Project; 2] {
        let Self { without, with } = self;
        match direction {
            Direction::Back => [with, without],
            Direction::Forward => [without, with],
        }
    }
}

/// Как правку выпустили в последний раз: сделали, отменили или повторили. Лежит под общим указателем: с ней уходят из-под
/// замка и сверяют её с чужими записями там.
#[derive(Debug)]
pub(super) struct Published {
    pair: Pair,
    revision: DocumentRevision,
    direction: Direction,
    /// Какой операцией.
    operation: Option<Operation>,
    /// Что займёт шаг, который её обратит. Считают, только когда спросили.
    claims: OnceLock<Claims>,
}

impl Published {
    /// Каким документ стал тогда и каким его вернёт шаг.
    const fn ends(&self) -> [&Project; 2] {
        self.pair.ends(self.direction)
    }

    pub(super) fn claims(&self) -> &Claims {
        self.claims.get_or_init(|| {
            let [from, to] = self.ends();
            to.claims_since(from)
        })
    }
}

/// Имя записи в истории. Место в списке меняется, когда забывают старое, а имя — нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct EntryNumber(u64);

/// Одна правка.
#[derive(Debug)]
pub(super) struct Entry {
    number: EntryNumber,
    signature: Signature,
    /// Как правка называет себя сама.
    change: DocumentChange,
    /// Где она сделана: туда отмена и приводит.
    place: Place,
    last: Arc<Published>,
    state: State,
    /// Чем шаг, который её обратит, задели версии, которых уже не помнят.
    settled: Vec<Contested>,
    /// Сколько весят снимки, которые держат рядом ради этой правки ([`super::beside`]).
    beside: usize,
}

impl Entry {
    fn pair(&self) -> &Pair {
        &self.last.pair
    }

    /// Правку выпустили заново: всё, что знали о её шаге, и всё, что держали рядом, относится к прошлому разу.
    fn publish(&mut self, last: Published, state: State) {
        self.beside = 0;
        self.last = Arc::new(last);
        self.state = state;
        self.settled = Vec::new();
    }
}

/// Одна правка из истории, как о ней рассказывают.
#[derive(Debug, Clone, Copy)]
pub struct PastEdit<'a> {
    pub signature: &'a Signature,
    /// Как правка называет себя сама.
    pub change: &'a DocumentChange,
    pub place: Place,
    /// Версия, которой она вышла в последний раз: сделали, отменили или повторили.
    pub revision: DocumentRevision,
    /// Стоит ли она в документе. Нет — автор её отменил и ещё может вернуть.
    pub is_standing: bool,
    last: &'a Arc<Published>,
}

impl PastEdit<'_> {
    /// Что она сделала. Стоит один указатель: сравнивают документы уже не держа истории.
    pub fn work(&self) -> PastWork {
        PastWork(Arc::clone(self.last))
    }
}

/// Документ до правки и после неё. Переживает и саму запись, если ту тем временем забыли.
#[derive(Debug, Clone)]
pub struct PastWork(Arc<Published>);

impl PastWork {
    pub fn before(&self) -> &Project {
        &self.0.pair.without
    }

    pub fn after(&self) -> &Project {
        &self.0.pair.with
    }
}

/// Куда шагают по истории.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Отменить последнюю правку автора.
    Back,
    /// Повторить последнюю отменённую.
    Forward,
}

/// Правка, которую предстоит обратить, и всё, что для этого нужно знать.
#[derive(Debug, Clone)]
pub(super) struct Reversal {
    pub(super) entry: EntryNumber,
    pub(super) direction: Direction,
    pub(super) last: Arc<Published>,
    /// Чем шаг задели версии, которых уже не помнят.
    pub(super) settled: Vec<Contested>,
    pub(super) place: Place,
    /// Описание для интерфейса.
    pub(super) change: DocumentChange,
    /// Соседи записи в цепочке снимков: документ с прошлой правкой и документ без следующей.
    before: Project,
    after: Option<Project>,
}

impl Reversal {
    /// Каким документ был сразу после обращаемой правки и каким — до неё.
    pub(super) fn ends(&self) -> [&Project; 2] {
        self.last.ends()
    }

    /// Версия, после которой чужие записи мешают шагу.
    pub(super) fn published(&self) -> DocumentRevision {
        self.last.revision
    }

    /// Операция, которую обратит шаг: правку, её отмену или повтор — смотря что выпустили последним.
    pub(super) fn operation(&self) -> Option<&Operation> {
        self.last.operation.as_ref()
    }

    /// Взвешивает всё, что понадобится истории, когда шаг переведёт документ из `current` в `next`.
    pub(super) fn measure(&self, current: &Project, next: &Project) -> Measured {
        let pair = self.turned(current, next);
        let measured = Measured::default()
            .with(&self.before, &pair.without)
            .with(&pair.without, &pair.with)
            .with(current, next);
        match &self.after {
            Some(after) => measured.with(&pair.with, after),
            None => measured,
        }
    }

    /// Документ без правки и с нею после шага.
    fn turned(&self, current: &Project, next: &Project) -> Pair {
        let (without, with) = match self.direction {
            Direction::Back => (next, current),
            Direction::Forward => (current, next),
        };
        Pair {
            without: without.clone(),
            with: with.clone(),
        }
    }
}

/// Последняя запись истории глазами того, кто готовит следующую: по ней заранее взвешивают то, что ляжет рядом.
#[derive(Debug, Clone)]
pub(super) struct Edge {
    last: Project,
    /// Документ с предпоследней правкой и документ без последней: набор текста её продолжает, и цепочка сойдётся здесь.
    joint: Option<[Project; 2]>,
}

impl Edge {
    /// Взвешивает новую запись: документ из `current` стал `next`.
    pub(super) fn measure(&self, current: &Project, next: &Project) -> Measured {
        let measured = Measured::default()
            .with(&self.last, current)
            .with(current, next);
        match &self.joint {
            Some([before, without]) => measured.with(before, without).with(without, next),
            None => measured,
        }
    }
}

/// Правки от старой к новой.
#[derive(Debug)]
pub struct History {
    entries: VecDeque<Entry>,
    /// Сколько записей уже заводили.
    numbered: u64,
    // Когда история начинает забывать самые старые записи.
    limits: HistoryLimits,
    weights: Weights,
}

impl History {
    // Открываем историю над готовым документом: отменять ещё нечего.
    pub fn new(document: &Project, limits: HistoryLimits, memory: &mut Memory) -> Self {
        Self::over(Weights::of(document, memory), limits)
    }

    /// То же, но сколько весит документ, скажут позже: [`Self::weights_mut`].
    pub(super) fn unweighed(document: &Project, limits: HistoryLimits) -> Self {
        Self::over(Weights::unweighed(document), limits)
    }

    const fn over(weights: Weights, limits: HistoryLimits) -> Self {
        Self {
            entries: VecDeque::new(),
            numbered: 0,
            limits,
            weights,
        }
    }

    pub(super) const fn weights(&self) -> &Weights {
        &self.weights
    }

    pub(super) const fn weights_mut(&mut self) -> &mut Weights {
        &mut self.weights
    }

    /// Что нужно знать, чтобы заранее взвесить следующую запись.
    pub(super) fn edge(&self, author: Author) -> Edge {
        let last = self.entries.back();
        let own = last.filter(|last| last.signature.author == author);
        let joint = own.map(|last| {
            let before = self.document_before(self.entries.len() - 1);
            [before.clone(), last.pair().without.clone()]
        });
        Edge {
            last: self.weights.last().clone(),
            joint,
        }
    }

    /// Документ, на котором кончается всё, что лежит в цепочке до записи `at`.
    fn document_before(&self, at: usize) -> &Project {
        let previous = at.checked_sub(1).and_then(|at| self.entries.get(at));
        previous.map_or_else(|| self.weights.first(), |entry| &entry.pair().with)
    }

    pub const fn limits(&self) -> HistoryLimits {
        self.limits
    }

    pub(super) const fn set_limits(&mut self, limits: HistoryLimits) {
        self.limits = limits;
    }

    /// Сколько состояний помнят вместе с тем, от которого история началась.
    pub fn states(&self) -> usize {
        self.entries.len() + 1
    }

    /// Продолжает последнюю запись тем же изменением: отмена вернёт сразу к его началу. Если последняя запись про другое,
    /// чужая или после неё документ менял кто-то ещё, заводится новая.
    pub(super) fn extend(&mut self, edit: Edit, memory: &mut Memory) {
        let continues = |last: &Entry| last.change == edit.change && last.place == edit.place;
        let last = self.takes_more(edit.signature.author, edit.before_revision);
        if last.is_some_and(continues) {
            self.replace_last(edit, memory);
        } else {
            self.record(edit, memory);
        }
    }

    /// Последняя запись теперь кончается этим состоянием, а описание у неё прежнее. Если дописывать нечего — правок ещё не
    /// было, часть их отменена, последняя чужая или стоит особняком, — это обычная новая запись.
    pub(super) fn amend(&mut self, edit: Edit, memory: &mut Memory) {
        let last = self.takes_more(edit.signature.author, edit.before_revision);
        if last.is_some() {
            self.replace_last(edit, memory);
        } else {
            self.record(edit, memory);
        }
    }

    /// Запись, к которой этому автору можно дописать: последняя, своя, стоящая и не особняком ([`Signature::standing_alone`]). `revision` — версия, которой она
    /// вышла: ушёл документ дальше — дописывать уже не к чему.
    pub(super) fn takes_more(&self, author: Author, revision: DocumentRevision) -> Option<&Entry> {
        let last = self.entries.back()?;
        let is_last = last.state == State::Done && last.last.revision == revision;
        let is_own = last.signature.author == author && !last.signature.stands_alone;
        (is_last && is_own).then_some(last)
    }

    fn replace_last(&mut self, edit: Edit, memory: &mut Memory) {
        let at = self.entries.len() - 1;
        let entry = &self.entries[at];
        let last = Published {
            pair: Pair {
                without: entry.pair().without.clone(),
                with: edit.after,
            },
            revision: edit.revision,
            direction: Direction::Back,
            // Запись зовётся операцией, которой начата: отмена вернёт к её началу.
            operation: entry.signature.operation.clone(),
            claims: OnceLock::new(),
        };
        self.put(at, last, State::Done, memory);
    }

    /// Запоминает новую правку. Отменённое этим же автором повторить уже нельзя, а чужое остаётся: его повтор сверят с тем,
    /// что записано с тех пор. Лишнее после этого убирает [`Self::make_room`].
    pub(super) fn record(&mut self, edit: Edit, memory: &mut Memory) {
        let author = edit.signature.author;
        for entry in &mut self.entries {
            if entry.state == State::Undone && entry.signature.author == author {
                entry.state = State::Gone;
            }
        }
        self.weights.push(memory, &edit.before, &edit.after);
        self.numbered += 1;
        self.entries.push_back(Entry {
            number: EntryNumber(self.numbered),
            last: Arc::new(Published {
                pair: Pair {
                    without: edit.before,
                    with: edit.after,
                },
                revision: edit.revision,
                direction: Direction::Back,
                operation: edit.signature.operation.clone(),
                claims: OnceLock::new(),
            }),
            signature: edit.signature,
            change: edit.change,
            place: edit.place,
            state: State::Done,
            settled: Vec::new(),
            beside: 0,
        });
    }

    fn drop_entry(&mut self, at: usize, memory: &mut Memory) -> Option<Entry> {
        if at == 0 {
            let oldest = self.entries.pop_front()?;
            self.weights.pop_front(memory, &oldest.pair().with);
            return Some(oldest);
        }
        let neighbours = neighbours(&self.entries, at);
        self.weights.remove(memory, at, &neighbours);
        self.entries.remove(at)
    }

    /// Правку `at` выпустили заново, и документы без неё и с нею теперь такие.
    fn put(&mut self, at: usize, last: Published, state: State, memory: &mut Memory) {
        let neighbours = neighbours(&self.entries, at);
        let (known, pair) = (self.entries[at].pair(), &last.pair);
        if !(known.without.is_same(&pair.without) && known.with.is_same(&pair.with)) {
            let documents = [&pair.without, &pair.with];
            self.weights.replace(memory, at, documents, &neighbours);
        }
        self.entries[at].publish(last, state);
    }

    /// Забывает самые старые шаги, пока прошлое не уложится в оба предела.
    #[cfg(test)]
    pub(super) fn make_room(&mut self, memory: &mut Memory) {
        while let Some(at) = self.excess(memory) {
            self.drop_entry(at, memory);
        }
    }

    /// Запись, которой в истории больше не место: повторить её уже нельзя, или её автору пора забыть самый старый шаг.
    fn excess(&self, memory: &Memory) -> Option<usize> {
        let mut entries = self.entries.iter();
        let gone = entries.position(|entry| entry.state == State::Gone);
        gone.or_else(|| {
            let author = self.has_too_much(memory)?;
            let mut entries = self.entries.iter();
            entries.position(|entry| entry.signature.author == author)
        })
    }

    /// Лишняя запись и всё, что нужно, чтобы её забыть. `None` — лишних нет.
    pub(super) fn superfluous(&self, memory: &Memory) -> Option<Superfluous> {
        let at = self.excess(memory)?;
        // Самую старую забывают вместе с началом цепочки, и взвешивать там нечего.
        let after = self.entries.get(at + 1).filter(|_| at > 0);
        Some(Superfluous {
            entry: self.entries[at].number,
            before: self.document_before(at).clone(),
            after: after.map(|entry| entry.pair().without.clone()),
        })
    }

    /// Забывает запись. Её уже могли забыть и без нас.
    pub(super) fn forget(&mut self, entry: EntryNumber, memory: &mut Memory) -> Option<Entry> {
        let at = self.position_of(entry)?;
        self.drop_entry(at, memory)
    }

    fn position_of(&self, entry: EntryNumber) -> Option<usize> {
        self.entries.iter().position(|one| one.number == entry)
    }

    /// Меняет вес того, что держат рядом с правкой. Забытой правке его приписать уже некому.
    pub(super) fn weigh_beside(
        &mut self,
        of: DocumentRevision,
        change: impl FnOnce(usize) -> usize,
    ) {
        let mut entries = self.entries.iter_mut();
        if let Some(entry) = entries.find(|entry| entry.last.revision == of) {
            entry.beside = change(entry.beside);
        }
    }

    /// Чьи шаги пора забывать: того, у кого их больше положенного, а когда не хватает памяти — того, чьи занимают больше
    /// всего.
    fn has_too_much(&self, memory: &Memory) -> Option<Author> {
        let states = self.limits.states.get();
        let is_heavy = memory.bytes() > self.limits.bytes;
        if !is_heavy && self.states() <= states {
            return None;
        }
        let mut held: BTreeMap<Author, (usize, usize)> = BTreeMap::new();
        for (entry, brought) in self.entries.iter().zip(self.weights.brought()) {
            let (steps, bytes) = held.entry(entry.signature.author).or_default();
            *steps += 1;
            *bytes += brought + entry.beside;
        }
        let mut crowded = held.iter().filter(|(_, (steps, _))| steps + 1 > states);
        if let Some((author, _)) = crowded.next() {
            return Some(*author);
        }
        let heavy = held.iter().filter(|(_, (steps, _))| *steps > LEAST_STEPS);
        let heavy = heavy.max_by_key(|(_, (_, bytes))| *bytes);
        heavy.filter(|_| is_heavy).map(|(author, _)| *author)
    }

    /// Шаги других авторов, сделанные раньше этой версии: её скоро забудут, и задела ли она их, выясняют сейчас. Потом
    /// спросить будет не у кого.
    pub(super) fn older_than(&self, version: &Version) -> Vec<(EntryNumber, Arc<Published>)> {
        let others = self.entries.iter().filter(|entry| {
            entry.state != State::Gone
                && entry.signature.author != version.author()
                && entry.last.revision < version.revision()
        });
        let others = others.map(|entry| (entry.number, Arc::clone(&entry.last)));
        others.collect()
    }

    /// Записывает, чем забытая версия задела шаг. Правку тем временем могли выпустить заново: тогда это уже не о ней.
    pub(super) fn settle(&mut self, entry: EntryNumber, of: &Arc<Published>, news: Vec<Contested>) {
        let mut entries = self.entries.iter_mut();
        let entry = entries.find(|one| one.number == entry && Arc::ptr_eq(&one.last, of));
        if let Some(entry) = entry {
            for next in news {
                note_latest(&mut entry.settled, next);
            }
        }
    }

    /// Правка, которую обратит шаг автора. `None` — шагать некуда.
    pub(super) fn next(&self, author: Author, direction: Direction) -> Option<Reversal> {
        let at = self.position(author, direction)?;
        let entry = &self.entries[at];
        // Отмена называет правку, к которой возвращает: она снова последняя.
        let told = match direction {
            Direction::Back => {
                let mut earlier = self.entries.range(..at).rev();
                earlier.find(|one| one.signature.author == author)
            }
            Direction::Forward => Some(entry),
        };
        let change = told.map_or(DocumentChange::Unchanged, |entry| entry.change.clone());
        Some(self.reversal(at, direction, change))
    }

    fn reversal(&self, at: usize, direction: Direction, change: DocumentChange) -> Reversal {
        let entry = &self.entries[at];
        let after = self.entries.get(at + 1);
        Reversal {
            entry: entry.number,
            direction,
            last: Arc::clone(&entry.last),
            settled: entry.settled.clone(),
            place: entry.place,
            change,
            before: self.document_before(at).clone(),
            after: after.map(|next| next.pair().without.clone()),
        }
    }

    /// Каким документ стал с версией `revision`: историю помнят и там, где версий не хранят.
    pub(super) fn document_at(&self, revision: DocumentRevision) -> Option<&Project> {
        let mut entries = self.entries.iter();
        let published = entries.find(|entry| entry.last.revision == revision)?;
        let [document, _] = published.last.ends();
        Some(document)
    }

    /// Всё, что ещё помнят, от старого к новому.
    pub(super) fn past(&self) -> impl DoubleEndedIterator<Item = PastEdit<'_>> {
        let kept = self.entries.iter();
        let kept = kept.filter(|entry| entry.state != State::Gone);
        kept.map(|entry| PastEdit {
            signature: &entry.signature,
            change: &entry.change,
            place: entry.place,
            revision: entry.last.revision,
            is_standing: entry.state == State::Done,
            last: &entry.last,
        })
    }

    /// Правки автора, которые стоят в документе, от последней к первой.
    pub(super) fn standing_of(&self, author: Author, what: Unwanted) -> Vec<Reversal> {
        let own = (0..self.entries.len()).rev().filter(|at| {
            let entry = &self.entries[*at];
            let is_named = match what {
                Unwanted::Edit(revision) => entry.last.revision == revision,
                Unwanted::From(revision) => entry.last.revision >= revision,
            };
            is_named && entry.state == State::Done && entry.signature.author == author
        });
        let own = own.map(|at| self.reversal(at, Direction::Back, DocumentChange::WorkReverted));
        own.collect()
    }

    /// Стоит ли правка в документе.
    pub(super) fn is_standing(&self, entry: EntryNumber) -> bool {
        let at = self.position_of(entry);
        at.is_some_and(|at| self.entries[at].state == State::Done)
    }

    /// Этих правок в документе больше нет, и вернуть их автор не сможет. Из списка их уберут, когда дойдут руки.
    pub(super) fn give_up(&mut self, entries: &[EntryNumber]) {
        for entry in &mut self.entries {
            if entries.contains(&entry.number) {
                entry.state = State::Gone;
            }
        }
    }

    /// Отменённое автором всегда стоит после сделанного им: новая правка отменённое стирает.
    fn position(&self, author: Author, direction: Direction) -> Option<usize> {
        let is_own =
            |entry: &Entry, state| entry.signature.author == author && entry.state == state;
        let mut entries = self.entries.iter();
        match direction {
            Direction::Back => entries.rposition(|entry| is_own(entry, State::Done)),
            Direction::Forward => entries.position(|entry| is_own(entry, State::Undone)),
        }
    }

    /// Помнят ли ещё правку, которую обращает шаг.
    pub(super) fn has(&self, reversal: &Reversal) -> bool {
        let at = self.position_of(reversal.entry);
        at.is_some_and(|at| Arc::ptr_eq(&self.entries[at].last, &reversal.last))
    }

    /// Шаг сделан: документ из `before` стал `after`.
    pub(super) fn turn(
        &mut self,
        reversal: &Reversal,
        [before, after]: [Project; 2],
        (revision, operation): (DocumentRevision, Option<Operation>),
        memory: &mut Memory,
    ) {
        let Some(at) = self.position_of(reversal.entry) else {
            return;
        };
        let (direction, state) = match reversal.direction {
            Direction::Back => (Direction::Forward, State::Undone),
            Direction::Forward => (Direction::Back, State::Done),
        };
        let last = Published {
            pair: reversal.turned(&before, &after),
            revision,
            direction,
            operation,
            claims: OnceLock::new(),
        };
        self.put(at, last, state, memory);
    }

    /// Есть ли автору куда шагнуть.
    pub fn can_step(&self, author: Author, direction: Direction) -> bool {
        self.position(author, direction).is_some()
    }
}

/// Соседи записи `at` в цепочке снимков.
fn neighbours(entries: &VecDeque<Entry>, at: usize) -> Neighbours<'_> {
    let before = at.checked_sub(1).and_then(|at| entries.get(at));
    Neighbours {
        before: before.map(|entry| &entry.pair().with),
        after: entries.get(at + 1).map(|entry| &entry.pair().without),
    }
}

/// Запись, которую пора забыть, и её соседи: без неё они встанут рядом.
#[derive(Debug)]
pub(super) struct Superfluous {
    pub(super) entry: EntryNumber,
    before: Project,
    after: Option<Project>,
}

impl Superfluous {
    pub(super) fn measure(&self) -> Measured {
        let after = self.after.as_ref().unwrap_or(&self.before);
        Measured::default().with(&self.before, after)
    }
}

/// Правка, которую только что выпустили.
#[derive(Debug, Clone)]
pub(super) struct Edit {
    pub(super) signature: Signature,
    pub(super) change: DocumentChange,
    pub(super) place: Place,
    pub(super) before: Project,
    pub(super) after: Project,
    /// Версия, поверх которой она легла, и та, которой стала.
    pub(super) before_revision: DocumentRevision,
    pub(super) revision: DocumentRevision,
}

// Итог Undo и Redo для интерфейса.
#[derive(Debug, Clone, PartialEq)]
pub enum HistoryOutcome {
    // Документ переведён в другое состояние.
    Restored(CommandOutcome),
    /// Шаг задел бы чужую работу: после правки в то же место писал кто-то ещё. Документ остался прежним.
    Disputed(Box<Conflict>),
    // Отменять (или повторять) нечего: история осталась прежней.
    NothingToDo,
}

// Реализация чтения итога истории.
impl HistoryOutcome {
    // Было ли состояние действительно восстановлено.
    pub fn is_restored(&self) -> bool {
        // Различаем восстановление и отказ без разбора полей результата.
        matches!(self, Self::Restored(_))
    }
}

// Причина отказа истории правок.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryError {
    // Открыт жест: сначала его нужно подтвердить или отменить.
    // Пока пользователь тянет слайдер, предпросмотр ещё не стал записью истории.
    GestureOpen,
}

/// Независимый пересчёт памяти: им сверяют счёт, который ведут на ходу.
#[cfg(test)]
pub(super) mod recount {
    use super::{Entry, History};
    use crate::model::project::Project;
    use std::collections::HashMap;

    /// Состояния, которые помнит история, по порядку.
    pub(in crate::editor) fn remembered(history: &History) -> Vec<&Project> {
        let pairs = history.entries.iter().map(Entry::pair);
        let pairs = pairs.flat_map(|pair| [&pair.without, &pair.with]);
        [history.weights.first()].into_iter().chain(pairs).collect()
    }

    /// Вес, посчитанный заново: у каждой цепочки свои перемены, а общие части — по одному разу на всех.
    pub(in crate::editor) fn recounted(chains: &[Vec<&Project>]) -> usize {
        let own = chains.iter().map(|states| {
            // Документ с одной правкой и документ без следующей — чаще всего один и тот же снимок.
            let steps = states.windows(2).filter(|pair| !pair[0].is_same(pair[1]));
            let steps = steps.map(|pair| pair[1].weight_apart(pair[0]).bytes);
            states[0].weight().bytes + steps.sum::<usize>()
        });
        let states = chains.iter().flatten();
        let parts = states.flat_map(|state| state.weight().parts);
        let parts: HashMap<usize, usize> = parts.map(|part| (part.address, part.bytes)).collect();
        own.sum::<usize>() + parts.values().sum::<usize>()
    }
}

#[cfg(test)]
#[path = "tests/history_memory.rs"]
mod tests;
