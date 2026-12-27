//! История правок документа: снимки состояний, курсор Undo/Redo и граница памяти.
//!
//! Запись истории — это снимок документа целиком, а не набор обратных команд.
//! Снимок возвращает состояние буквально: идентификаторы, диапазоны, порядок клипов и даже
//! счётчик выдачи идентификаторов приходят такими же, какими были до изменения.
//! Соседние снимки держат неизменённое вместе, поэтому запись стоит столько, сколько весит сама правка.
//! Историю ограничивают и число состояний, и их общая память: самые старые забываются, свежие остаются.
//!
//! Курсор указывает на запись, состояние которой стоит в живом документе контроллера.
//! Пока открыт жест, живой документ уходит вперёд, а курсор стоит на месте: именно поэтому
//! отмена жеста возвращает состояние до его начала и не трогает записи истории.

// Импортируем двухстороннюю очередь: вытеснять старые записи дешевле с начала списка.
use std::{
    collections::{HashMap, VecDeque},
    num::NonZeroUsize,
};

// Импортируем документ проекта: история хранит его снимки.
use crate::model::project::{Place, Project};
use crate::model::weight::{Own, SharedPart};

// Импортируем результат команды и описание изменения.
use super::outcome::{CommandOutcome, DocumentChange};

/// Сколько состояний держит история по умолчанию.
pub const HISTORY_CAPACITY: usize = 200;

/// Сколько памяти история занимает самое большее, если не сказано иначе. Обычной истории хватает сотой доли:
/// предел нужен правкам, которые каждый раз меняют много, — большим таблицам и длинной обводке предметов.
const HISTORY_BYTES: usize = 1 << 30;

/// Нынешнее состояние и ещё одно: последнюю правку можно отменить, сколько бы памяти она ни заняла.
const LEAST_STATES: usize = 2;

/// Сколько истории держать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryLimits {
    /// Состояний вместе с нынешним.
    pub states: NonZeroUsize,
    /// Памяти на все состояния вместе. То, что они делят между собой, считается один раз.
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

// Одна запись истории: состояние документа и изменение, которое к нему привело.
#[derive(Debug, Clone)]
struct HistoryEntry {
    // Состояние документа на этой записи.
    document: Project,
    // Изменение, которое привело к этому состоянию.
    // У начальной записи описания нет: документ ещё никто не менял.
    change: DocumentChange,
    /// Где это изменение сделано.
    place: Place,
    /// Чем запись отличается от предыдущей по памяти.
    step: Step,
}

/// То, чего у предыдущего состояния нет, и то, чего нет уже у этого.
#[derive(Debug, Clone, Default)]
struct Step {
    brought: Own,
    left: Own,
}

impl Step {
    fn between(before: &Project, after: &Project) -> Self {
        Self {
            brought: after.weight_apart(before),
            left: before.weight_apart(after),
        }
    }
}

// Состояние, которое история отдаёт на восстановление: документ и описание изменения.
// Тип внутренний: наружу историю отдаёт контроллер готовым результатом команды.
#[derive(Debug, Clone)]
pub(super) struct HistorySnapshot {
    // Документ, которым контроллер заменит живой.
    pub(super) document: Project,
    // Изменение, которое отменено (или повторено): его читает интерфейс для подписи.
    pub(super) change: DocumentChange,
    /// Монтаж и вид графики, в которых сделана правка: туда шаг истории и приводит.
    pub(super) place: Place,
}

// История правок документа: записи от старой к новой и курсор текущего состояния.
#[derive(Debug)]
pub struct History {
    // Записи истории в хронологическом порядке.
    entries: VecDeque<HistoryEntry>,
    // Номер записи, состояние которой сейчас стоит в документе.
    cursor: usize,
    // Когда история начинает забывать самые старые записи.
    limits: HistoryLimits,
    held: Held,
}

/// Память всех записей: вес первой и всё, что принесла каждая следующая.
#[derive(Debug, Default)]
struct Held {
    /// Клип, который ушёл и вернулся через запись прежним, посчитан дважды: точный учёт обходил бы всю историю на каждую
    /// правку. Тяжёлое под общими указателями посчитано по одному разу.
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

impl Held {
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

// Реализация истории: запись изменений, Undo, Redo и граница памяти.
impl History {
    // Открываем историю над готовым документом: первая запись — состояние на момент загрузки.
    pub fn new(document: &Project, limits: HistoryLimits) -> Self {
        let mut entries = VecDeque::new();
        // Первая запись — исходное состояние документа.
        entries.push_back(HistoryEntry {
            // Снимок делается один раз на загрузку проекта, а не на каждый кадр.
            document: document.clone(),
            // Исходное состояние ничем не заслужено: описывать нечего.
            change: DocumentChange::Unchanged,
            place: Place::MAIN,
            step: Step::default(),
        });
        let mut held = Held::default();
        held.gain(&document.weight());
        // Курсор стоит на единственной записи.
        Self {
            // Записи истории.
            entries,
            // Номер текущей записи.
            cursor: 0,
            limits,
            held,
        }
    }

    pub const fn limits(&self) -> HistoryLimits {
        self.limits
    }

    pub fn size(&self) -> HistorySize {
        HistorySize {
            states: self.entries.len(),
            bytes: self.held.bytes,
        }
    }

    /// Продолжает последнюю запись тем же изменением: отмена вернёт сразу к его началу.
    /// Если последняя запись про другое, заводится новая.
    pub(super) fn extend(&mut self, document: &Project, place: Place, change: DocumentChange) {
        let is_last = self.cursor + 1 == self.entries.len();
        let last = &self.entries[self.cursor];
        if self.cursor > 0 && is_last && last.change == change && last.place == place {
            self.replace_last(document);
        } else {
            self.record(document, place, change);
        }
    }

    /// Последняя запись теперь кончается этим состоянием, а описание у неё прежнее. `false` — дописывать нечего: правок
    /// ещё не было или часть их отменена.
    pub(super) fn amend(&mut self, document: &Project) -> bool {
        let is_last = self.cursor + 1 == self.entries.len();
        let can_amend = self.cursor > 0 && is_last;
        if can_amend {
            self.replace_last(document);
        }
        can_amend
    }

    /// Последняя запись, у которой есть предыдущая, кончается теперь другим состоянием.
    fn replace_last(&mut self, document: &Project) {
        let step = Step::between(&self.entries[self.cursor - 1].document, document);
        let entry = &mut self.entries[self.cursor];
        self.held.gain(&step.brought);
        self.held.lose(&entry.step.brought);
        entry.step = step;
        entry.document = document.clone();
        self.forget_oldest();
    }

    // Записываем состояние после изменения документа.
    // Новое изменение после Undo стирает повторяемую ветку: история снова становится линейной.
    pub(super) fn record(&mut self, document: &Project, place: Place, change: DocumentChange) {
        // Отбрасываем всё, что стояло после курсора: повторять его уже нельзя.
        for undone in self.entries.drain(self.cursor + 1..).rev() {
            self.held.lose(&undone.step.brought);
        }
        let step = Step::between(self.current(), document);
        self.held.gain(&step.brought);
        // Дописываем состояние после изменения.
        self.entries.push_back(HistoryEntry {
            // Снимок живого документа: восстановление не пересчитывает монтаж заново.
            document: document.clone(),
            // Описание изменения, которое привело к этому состоянию.
            change,
            place,
            step,
        });
        // Курсор встаёт на свежую запись.
        self.cursor = self.entries.len() - 1;
        // Держим память истории в границе.
        self.forget_oldest();
    }

    // Забываем самые старые состояния, пока не уложимся в оба предела.
    fn forget_oldest(&mut self) {
        // Вытеснение идёт с начала списка: там лежит самое старое состояние.
        while self.entries.len() > self.limits.states.get()
            || (self.held.bytes > self.limits.bytes && self.entries.len() > LEAST_STATES)
        {
            // Отбрасываем самую старую запись. Общее со следующей остаётся: его держит она.
            self.entries.pop_front();
            if let Some(oldest) = self.entries.front() {
                self.held.lose(&oldest.step.left);
            }
            // Курсор сдвигается вместе со списком: он считает записи от начала.
            self.cursor -= 1;
        }
    }

    // Отменяем последнее изменение: отдаём состояние записи под курсором.
    pub(super) fn undo(&mut self) -> Option<HistorySnapshot> {
        // Курсор на первой записи: отменять нечего, документ стоит на исходном состоянии.
        if self.cursor == 0 {
            // Честный отказ вместо холостого восстановления.
            return None;
        }
        // Шагаем на запись назад по истории.
        let undone = self.entries[self.cursor].place;
        self.cursor -= 1;
        // Возвращаем состояние, в которое вернётся документ.
        Some(self.snapshot(undone))
    }

    // Повторяем отменённое изменение: отдаём состояние следующей записи.
    pub(super) fn redo(&mut self) -> Option<HistorySnapshot> {
        // Курсор на последней записи: повторять нечего.
        if self.cursor + 1 >= self.entries.len() {
            // Честный отказ вместо холостого восстановления.
            return None;
        }
        // Шагаем на запись вперёд по истории.
        self.cursor += 1;
        // Возвращаем состояние, в которое вернётся документ.
        Some(self.snapshot(self.entries[self.cursor].place))
    }

    // Отдаём копию состояния на курсоре: контроллер заменит ею живой документ.
    fn snapshot(&self, place: Place) -> HistorySnapshot {
        // Запись под курсором соответствует состоянию до (или после) отменяемого изменения.
        let entry = &self.entries[self.cursor];
        // Копия нужна потому, что история остаётся владельцем своих снимков.
        HistorySnapshot {
            // Документ копируется один раз на нажатие Undo или Redo.
            document: entry.document.clone(),
            // Описание изменения копируется вместе с состоянием.
            change: entry.change.clone(),
            place,
        }
    }

    // Состояние документа на курсоре: к нему возвращает отмена жеста.
    pub(super) fn current(&self) -> &Project {
        // Отдаём снимок по ссылке: копию делает только тот, кто меняет документ.
        &self.entries[self.cursor].document
    }

    // Есть ли что отменять.
    pub fn can_undo(&self) -> bool {
        // Отменять можно всё, что стоит до курсора.
        self.cursor > 0
    }

    // Есть ли что повторять.
    pub fn can_redo(&self) -> bool {
        // Повторять можно всё, что стоит после курсора.
        self.cursor + 1 < self.entries.len()
    }
}

// Итог Undo и Redo для интерфейса.
#[derive(Debug, Clone, PartialEq)]
pub enum HistoryOutcome {
    // Документ переведён в другое состояние.
    // Описание изменения в результате — то, которое отменено (или повторено).
    Restored(CommandOutcome),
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
    use crate::editor::Basis;
    use crate::editor::{EditorCommand, apply_to};
    use crate::model::fixtures::{Fixture, FixtureId};
    use crate::model::knowledge::Knowledge;
    use crate::model::project::{GapPolicy, LinkPolicy};

    /// Вес, посчитанный заново по всем записям подряд: общие части — по одному разу на всю историю.
    fn recounted(history: &History) -> usize {
        let states = history.entries.iter().map(|entry| &entry.document);
        let states: Vec<&Project> = states.collect();
        let steps = states.windows(2);
        let steps = steps.map(|pair| pair[1].weight_apart(pair[0]).bytes);
        let parts = states.iter().flat_map(|state| state.weight().parts);
        let parts: HashMap<usize, usize> = parts.map(|part| (part.address, part.bytes)).collect();
        states[0].weight().bytes + steps.sum::<usize>() + parts.values().sum::<usize>()
    }

    /// Правки, отмены, дописывание последней записи и вытеснение ведут один и тот же счёт.
    #[test]
    fn bytes_are_kept_right_through_every_change_of_the_list() {
        let mut document = Fixture::load(FixtureId::MixedMedia).into_project();
        let limits = HistoryLimits {
            states: NonZeroUsize::new(6).unwrap(),
            ..HistoryLimits::default()
        };
        let mut history = History::new(&document, limits);
        assert_eq!(history.size().bytes, recounted(&history));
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
            apply_to(
                &mut document,
                Place::MAIN,
                command,
                Basis::AsShown(&Knowledge::default()),
            )
            .unwrap();
            match turn % 5 {
                0..=2 => {
                    history.record(&document, Place::MAIN, DocumentChange::ProjectMatchedToClip)
                }
                // После отмены дописывать нечего: правка встаёт новой записью.
                3 if history.amend(&document) => {}
                _ => history.extend(&document, Place::MAIN, DocumentChange::ProjectMatchedToClip),
            }
            assert_eq!(history.size().bytes, recounted(&history), "правка {turn}");
            if turn % 7 == 6 {
                history.undo().unwrap();
                document = history.undo().unwrap().document;
                assert_eq!(history.size().bytes, recounted(&history), "отмена {turn}");
            }
        }
    }
}
