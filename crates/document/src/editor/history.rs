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
    author::{Author, Signature},
    conflict::{Conflict, Contested},
    history_step::note_contested,
    outcome::{CommandOutcome, DocumentChange, DocumentRevision},
    versions::Version,
    weights::{Memory, Neighbours, Weights},
};
use crate::model::{
    dispute::Claims,
    project::{Place, Project},
};
use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroUsize,
    sync::OnceLock,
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
}

/// Документ без правки и с нею.
#[derive(Debug, Clone)]
pub(super) struct Pair {
    pub(super) without: Project,
    pub(super) with: Project,
}

/// Одна правка.
#[derive(Debug)]
struct Entry {
    signature: Signature,
    /// Как правка называет себя сама.
    change: DocumentChange,
    /// Где она сделана: туда отмена и приводит.
    place: Place,
    /// Какими документ видели, когда правку выпустили в последний раз: сделали, отменили или повторили.
    pair: Pair,
    published: DocumentRevision,
    state: State,
    /// Что займёт шаг, который её обратит. Считают, только когда спросили.
    claims: OnceLock<Claims>,
    /// Чем его задели версии, которых уже не помнят.
    settled: Vec<Contested>,
}

impl Entry {
    /// Каким документ стал, когда правку выпустили в последний раз, и каким его вернёт шаг.
    const fn ends(&self) -> [&Project; 2] {
        let Pair { without, with } = &self.pair;
        match self.state {
            State::Done => [with, without],
            State::Undone => [without, with],
        }
    }

    fn claims(&self) -> &Claims {
        self.claims.get_or_init(|| {
            let [from, to] = self.ends();
            to.claims_since(from)
        })
    }

    /// Правку выпустили заново: всё, что знали о её шаге, относится к прошлому разу.
    fn publish(&mut self, pair: Pair, state: State, revision: DocumentRevision) {
        self.pair = pair;
        self.state = state;
        self.published = revision;
        self.claims = OnceLock::new();
        self.settled = Vec::new();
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
    /// Место записи в истории. Верно, пока документ в той же версии.
    pub(super) at: usize,
    pub(super) direction: Direction,
    pub(super) pair: Pair,
    /// Версия, после которой чужие записи мешают шагу.
    pub(super) published: DocumentRevision,
    /// Чем шаг задели версии, которых уже не помнят.
    pub(super) settled: Vec<Contested>,
    pub(super) place: Place,
    /// Описание для интерфейса.
    pub(super) change: DocumentChange,
}

impl Reversal {
    /// Каким документ был сразу после обращаемой правки и каким — до неё.
    pub(super) const fn ends(&self) -> [&Project; 2] {
        let Pair { without, with } = &self.pair;
        match self.direction {
            Direction::Back => [with, without],
            Direction::Forward => [without, with],
        }
    }
}

/// Правки от старой к новой.
#[derive(Debug)]
pub struct History {
    entries: VecDeque<Entry>,
    // Когда история начинает забывать самые старые записи.
    limits: HistoryLimits,
    weights: Weights,
}

impl History {
    // Открываем историю над готовым документом: отменять ещё нечего.
    pub fn new(document: &Project, limits: HistoryLimits, memory: &mut Memory) -> Self {
        Self {
            entries: VecDeque::new(),
            limits,
            weights: Weights::of(document, memory),
        }
    }

    pub const fn limits(&self) -> HistoryLimits {
        self.limits
    }

    /// Сколько состояний помнят вместе с тем, от которого история началась.
    pub fn states(&self) -> usize {
        self.entries.len() + 1
    }

    /// Продолжает последнюю запись тем же изменением: отмена вернёт сразу к его началу. Если последняя запись про другое,
    /// чужая или после неё документ менял кто-то ещё, заводится новая.
    pub(super) fn extend(&mut self, edit: Published, memory: &mut Memory) {
        let continues = |last: &Entry| {
            last.change == edit.change
                && last.place == edit.place
                && last.signature.author == edit.signature.author
        };
        if self.last_done(edit.before_revision).is_some_and(continues) {
            self.replace_last(edit, memory);
        } else {
            self.record(edit, memory);
        }
    }

    /// Последняя запись теперь кончается этим состоянием, а описание у неё прежнее. Если дописывать нечего — правок ещё не
    /// было, часть их отменена или последняя чужая, — это обычная новая запись.
    pub(super) fn amend(&mut self, edit: Published, memory: &mut Memory) {
        let is_own = |last: &Entry| last.signature.author == edit.signature.author;
        if self.last_done(edit.before_revision).is_some_and(is_own) {
            self.replace_last(edit, memory);
        } else {
            self.record(edit, memory);
        }
    }

    /// Последняя запись, если документ и сейчас такой, каким она его оставила.
    fn last_done(&self, revision: DocumentRevision) -> Option<&Entry> {
        let last = self.entries.back()?;
        (last.state == State::Done && last.published == revision).then_some(last)
    }

    fn replace_last(&mut self, edit: Published, memory: &mut Memory) {
        let at = self.entries.len() - 1;
        let without = self.entries[at].pair.without.clone();
        let with = edit.after;
        let pair = Pair { without, with };
        self.put(at, (pair, State::Done), edit.revision, memory);
    }

    /// Запоминает новую правку. Отменённое этим же автором повторить уже нельзя, а чужое остаётся: его повтор сверят с тем,
    /// что записано с тех пор. Лишнее после этого убирает [`Self::make_room`].
    pub(super) fn record(&mut self, edit: Published, memory: &mut Memory) {
        let author = edit.signature.author;
        for at in (0..self.entries.len()).rev() {
            let entry = &self.entries[at];
            if entry.state == State::Undone && entry.signature.author == author {
                self.drop_entry(at, memory);
            }
        }
        self.weights.push(memory, &edit.before, &edit.after);
        self.entries.push_back(Entry {
            signature: edit.signature,
            change: edit.change,
            place: edit.place,
            pair: Pair {
                without: edit.before,
                with: edit.after,
            },
            published: edit.revision,
            state: State::Done,
            claims: OnceLock::new(),
            settled: Vec::new(),
        });
    }

    fn drop_entry(&mut self, at: usize, memory: &mut Memory) {
        if at == 0 {
            if let Some(oldest) = self.entries.pop_front() {
                self.weights.pop_front(memory, &oldest.pair.with);
            }
            return;
        }
        let neighbours = neighbours(&self.entries, at);
        self.weights.remove(memory, at, &neighbours);
        self.entries.remove(at);
    }

    /// Правку `at` выпустили заново, и документы без неё и с нею теперь такие.
    fn put(
        &mut self,
        at: usize,
        (pair, state): (Pair, State),
        revision: DocumentRevision,
        memory: &mut Memory,
    ) {
        let neighbours = neighbours(&self.entries, at);
        let known = &self.entries[at].pair;
        if !(known.without.is_same(&pair.without) && known.with.is_same(&pair.with)) {
            let documents = [&pair.without, &pair.with];
            self.weights.replace(memory, at, documents, &neighbours);
        }
        self.entries[at].publish(pair, state, revision);
    }

    /// Забывает самые старые шаги, пока прошлое не уложится в оба предела.
    pub(super) fn make_room(&mut self, memory: &mut Memory) {
        while let Some(author) = self.has_too_much(memory) {
            let mut entries = self.entries.iter();
            let Some(oldest) = entries.position(|entry| entry.signature.author == author) else {
                return;
            };
            self.drop_entry(oldest, memory);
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
            *bytes += brought;
        }
        let mut crowded = held.iter().filter(|(_, (steps, _))| steps + 1 > states);
        if let Some((author, _)) = crowded.next() {
            return Some(*author);
        }
        let heavy = held.iter().filter(|(_, (steps, _))| *steps > LEAST_STEPS);
        let heavy = heavy.max_by_key(|(_, (_, bytes))| *bytes);
        heavy.filter(|_| is_heavy).map(|(author, _)| *author)
    }

    /// Версию забывают. Задела ли она шаг другого автора, выясняют сейчас: потом спросить будет не у кого.
    pub(super) fn settle(&mut self, version: &Version) {
        let touched = |entry: &&mut Entry| {
            entry.signature.author != version.author() && entry.published < version.revision()
        };
        let mut touched = self.entries.iter_mut().filter(touched).peekable();
        if touched.peek().is_none() {
            return;
        }
        let written = version.claims().by_object();
        for entry in touched {
            let mut settled = std::mem::take(&mut entry.settled);
            note_contested(&mut settled, entry.claims(), (version, &written));
            entry.settled = settled;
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
        Some(Reversal {
            at,
            direction,
            pair: entry.pair.clone(),
            published: entry.published,
            settled: entry.settled.clone(),
            place: entry.place,
            change: told.map_or(DocumentChange::Unchanged, |entry| entry.change.clone()),
        })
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

    /// Шаг сделан: документ из `before` стал `after`.
    pub(super) fn turn(
        &mut self,
        reversal: &Reversal,
        [before, after]: [Project; 2],
        revision: DocumentRevision,
        memory: &mut Memory,
    ) {
        let (pair, state) = match reversal.direction {
            Direction::Back => (
                Pair {
                    without: after,
                    with: before,
                },
                State::Undone,
            ),
            Direction::Forward => (
                Pair {
                    without: before,
                    with: after,
                },
                State::Done,
            ),
        };
        self.put(reversal.at, (pair, state), revision, memory);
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
        before: before.map(|entry| &entry.pair.with),
        after: entries.get(at + 1).map(|entry| &entry.pair.without),
    }
}

/// Правка, которую только что выпустили.
#[derive(Debug, Clone)]
pub(super) struct Published {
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::editor::{Basis, versions::Versions};
    use crate::editor::{EditorCommand, apply_to};
    use crate::model::fixtures::{Fixture, FixtureId};
    use crate::model::knowledge::Knowledge;
    use crate::model::project::{GapPolicy, LinkPolicy};
    use std::collections::HashMap;

    /// Состояния, которые помнит история, по порядку.
    fn remembered(history: &History) -> Vec<&Project> {
        let pairs = history.entries.iter().map(|entry| &entry.pair);
        let pairs = pairs.flat_map(|pair| [&pair.without, &pair.with]);
        [history.weights.first()].into_iter().chain(pairs).collect()
    }

    /// Вес, посчитанный заново: у каждой цепочки свои перемены, а общие части — по одному разу на всех.
    fn recounted(chains: &[Vec<&Project>]) -> usize {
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

    /// Правки, отмены, дописывание последней записи и вытеснение ведут один и тот же счёт, общий с версиями.
    #[test]
    fn bytes_are_kept_right_through_every_change_of_the_list() {
        let mut document = Fixture::load(FixtureId::MixedMedia).into_project();
        let limits = HistoryLimits {
            states: NonZeroUsize::new(6).unwrap(),
            ..HistoryLimits::default()
        };
        let mut memory = Memory::default();
        let mut history = History::new(&document, limits, &mut memory);
        assert_eq!(memory.bytes(), recounted(&[remembered(&history)]));
        let mut revision = DocumentRevision::INITIAL;
        let mut versions = Versions::new(&document, revision);
        versions.keep(&mut memory);
        let count = |history: &History, versions: &Versions| {
            recounted(&[remembered(history), versions.remembered()])
        };
        for turn in 0..40_usize {
            let clips: Vec<_> = document
                .tracks()
                .iter()
                .flat_map(|track| track.clips())
                .collect();
            let clip = clips[turn % clips.len()].clone();
            let command = if turn % 9 == 8 && clips.len() > 1 {
                EditorCommand::DeleteClips {
                    clips: vec![clip.id()],
                    gap: GapPolicy::Keep,
                    links: LinkPolicy::IgnoreLinks,
                }
            } else {
                let mut style = clip.style().clone();
                style.opacity = turn as f32;
                EditorCommand::SetClipStyle {
                    clip: clip.id(),
                    style,
                }
            };
            let before = document.clone();
            apply_to(
                &mut document,
                Place::MAIN,
                command,
                Basis::AsShown(&Knowledge::default()),
            )
            .unwrap();
            let before_revision = revision;
            revision = revision.advanced();
            // Каждый третий раз правит другой: его отменённое чужая правка не стирает, а своё лежит в середине списка.
            let author = Author::new(u64::from(turn % 3 == 2));
            let edit = Published {
                signature: Signature::of(author),
                change: DocumentChange::ProjectMatchedToClip,
                place: Place::MAIN,
                before,
                after: document.clone(),
                before_revision,
                revision,
            };
            let snapshots = [edit.before.clone(), edit.after.clone()];
            let version = Version::new(revision, edit.signature.clone(), snapshots);
            versions.push(version, &mut memory);
            match turn % 5 {
                0..=2 => history.record(edit, &mut memory),
                // После отмены дописывать нечего: правка встаёт новой записью.
                3 => history.amend(edit, &mut memory),
                _ => history.extend(edit, &mut memory),
            }
            let told = format!("правка {turn}");
            assert_eq!(memory.bytes(), count(&history, &versions), "{told}");
            history.make_room(&mut memory);
            while versions.count() > 4 {
                assert!(versions.forget_oldest(&mut memory).is_some());
            }
            assert_eq!(memory.bytes(), count(&history, &versions), "{told}");
            let own = history.entries.iter();
            let own = own.filter(|entry| entry.signature.author == author);
            assert!(own.count() < 6, "{told}");
            if turn % 7 == 6 {
                for _ in 0..2 {
                    let step = history.next(author, Direction::Back).unwrap();
                    let [_, to] = step.ends();
                    let (was, to) = (document.clone(), to.clone());
                    document = to.clone();
                    revision = revision.advanced();
                    history.turn(&step, [was, to], revision, &mut memory);
                    assert_eq!(memory.bytes(), count(&history, &versions), "{told}");
                }
            }
        }
        assert_eq!(history.states(), 11, "по пять шагов у каждого");
        while versions.forget_oldest(&mut memory).is_some() {}
        versions.stop_keeping(&mut memory);
        assert_eq!(memory.bytes(), recounted(&[remembered(&history)]));
    }
}
