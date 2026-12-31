//! Реестр работ. Он помнит, что заказано и чем кончилось; считают исполнители — столы, помощники, нейросети.
mod calls;
mod customer;
mod entry;
mod errand;
mod run;

pub use errand::Errand;
pub use run::{JobRun, Pulse, StopFlag};

pub(crate) use customer::Customer;

use crate::{
    bell::{Bell, Ear},
    clients::Standing,
    limits::QueueLimits,
    reasons,
    rights::Permit,
};
use calls::Calls;
use customer::Load;
use entry::{Entry, Stage, WrongStep};
use protocol::{
    ClientId, InputVersions, Job, JobId, JobInput, JobLimits, JobState, OperationId, Priority,
    Refusal, RefusalCode, Value,
};
use serde_json::Map;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

/// Имя, под которым среди версий входа работы лежит номер проекта. Есть оно только у той, что считает для документа.
pub(crate) const PROJECT_INPUT: &str = "project";

/// Что делать с работой, когда заказчик отключился.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WhenClientLeaves {
    #[default]
    Stop,
    /// Доделать: экспорт, поставленный на ночь. Отзыв права остановит и её.
    Finish,
}

/// Входы работы к её концу.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Inputs<'a> {
    Now(&'a InputVersions),
    /// Документа, для которого считали, больше нет.
    Gone,
}

impl Inputs<'_> {
    fn are_still(self, ordered: &InputVersions) -> bool {
        let Self::Now(current) = self else {
            return false;
        };
        let project = ordered.get(PROJECT_INPUT);
        let is_same_project = project.is_none_or(|own| current.get(PROJECT_INPUT) == Some(own));
        is_same_project && are_same_inputs(ordered, current)
    }
}

/// Те ли это входы, проект не в счёт. Появился такой, которого при заказе не было, — это тоже перемена: считали без него.
fn are_same_inputs(ordered: &InputVersions, current: &InputVersions) -> bool {
    let own = |(name, _): &(&String, &u64)| name.as_str() != PROJECT_INPUT;
    ordered.iter().filter(own).eq(current.iter().filter(own))
}

/// Чьим остаётся результат, когда проект меняют на другой.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResultIs {
    /// Проекта, для которого считали: другому он не нужен.
    #[default]
    ForItsProject,
    /// Сам по себе: видео записано в файл, какой бы проект ни был открыт теперь. Это уже случилось, и просьба остановиться,
    /// которая пришла следом, случившегося не отменяет.
    OnItsOwn,
}

#[derive(Clone, Debug, PartialEq)]
pub struct JobOrder {
    /// Семантическое имя: «media.probe», «export.video».
    pub kind: String,
    pub priority: Priority,
    /// Для какой версии документа считают.
    pub input: Option<JobInput>,
    /// Всё, от чего зависит результат. К концу работы хоть что-то стало другим, пропало или прибавилось — результат не принимается.
    pub versions: InputVersions,
    /// Без чего эту работу не начинать.
    pub after: Vec<JobId>,
    pub limits: JobLimits,
    pub can_cancel: bool,
    pub when_client_leaves: WhenClientLeaves,
    pub operation: Option<OperationId>,
    pub result: ResultIs,
    /// Всё, что нужно исполнителю сверх имени работы. Ядро не смотрит, что это.
    pub errand: Option<Errand>,
    /// Что заказчику надо знать сразу, до первого шага: лицензия того, что скачают. Уходит в ответе вместе с номером работы.
    pub answer: Map<String, Value>,
}

impl JobOrder {
    /// Работа без пределов и зависимостей, которую можно отменить.
    pub fn new(kind: impl Into<String>, priority: Priority) -> Self {
        Self {
            kind: kind.into(),
            priority,
            input: None,
            versions: InputVersions::new(),
            after: Vec::new(),
            limits: JobLimits::default(),
            can_cancel: true,
            when_client_leaves: WhenClientLeaves::default(),
            operation: None,
            result: ResultIs::default(),
            errand: None,
            answer: Map::new(),
        }
    }
}

/// Почему работу такого вида не берут.
enum Unserved {
    /// Программа заканчивает.
    ForGood,
    /// Исполнители кончились, но могут и вернуться.
    ForNow(Refusal),
}

impl Unserved {
    fn refusal(&self) -> Refusal {
        match self {
            Self::ForGood => {
                Refusal::new(RefusalCode::Unavailable).because(reasons::SESSION_CLOSING)
            }
            Self::ForNow(why) => why.clone(),
        }
    }
}

/// Чем кончилось у исполнителя.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Done(Option<Value>),
    Failed(Refusal),
    /// Остановился, как велели.
    Stopped,
}

/// Что стало с результатом. Применять его к документу можно, только если он принят, под тем же замком.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "результат применяют, только если он принят"]
pub enum Settled {
    Accepted,
    /// Вход успел измениться: считали не то, что теперь нужно.
    Outdated,
    /// Работу остановили раньше, чем пришёл результат.
    Stopped,
    Failed,
}

/// Что исполнитель сообщает по ходу дела.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Report {
    /// Доля от нуля до единицы. `None` — сколько осталось, неизвестно.
    pub progress: Option<f32>,
    pub memory_bytes: u64,
}

/// Состояние работы вместе с правом, по которому её заказали: без него итог не показывают и заказчику.
#[derive(Clone)]
pub(crate) struct JobView {
    pub job: Job,
    pub permit: Option<Permit>,
}

pub(crate) struct Jobs {
    active: BTreeMap<JobId, Entry>,
    finished: VecDeque<JobView>,
    last: u64,
    /// Когда коннектор обслужили в последний раз: сотня работ одного не держит остальных.
    served: BTreeMap<Standing, u64>,
    kernel_served: u64,
    turns: u64,
    loads: BTreeMap<ClientId, Load>,
    /// О чём ещё не рассказано событием.
    changes: Vec<JobView>,
    /// Поручения работ, до которых исполнитель так и не дошёл.
    unstarted: Vec<Errand>,
    /// Виды работ, исполнять которые некому.
    unserved: BTreeMap<String, Unserved>,
    /// Кого звать за работой.
    executors: Calls,
    /// Будит тех, кто смотрит за исполнителями и сдаёт отложенное: работе велено остановиться, или готовое поехало на место.
    for_overseers: Bell,
    for_tick: Bell,
}

impl Jobs {
    /// `for_tick` будит сессию, когда исполнитель пропал: сам он об этом уже не скажет.
    pub fn new(for_overseers: Bell, for_tick: Bell) -> Self {
        Self {
            active: BTreeMap::new(),
            finished: VecDeque::new(),
            last: 0,
            served: BTreeMap::new(),
            kernel_served: 0,
            turns: 0,
            loads: BTreeMap::new(),
            changes: Vec::new(),
            unstarted: Vec::new(),
            unserved: BTreeMap::new(),
            executors: Calls::default(),
            for_overseers,
            for_tick,
        }
    }

    /// Слышит о работах этих видов: появилась готовая, или начатой велено остановиться.
    pub fn ear_for(&mut self, kinds: &[&str]) -> Ear {
        self.executors.ear(kinds)
    }

    /// Поручения, которые больше никому не нужны. Освобождают их вне замка: внутри бывает целый проект.
    pub fn take_unstarted(&mut self) -> Vec<Errand> {
        std::mem::take(&mut self.unstarted)
    }

    pub fn take_changes(&mut self) -> Vec<JobView> {
        std::mem::take(&mut self.changes)
    }

    /// Незаконченные, за ними законченные, которые ещё помнятся.
    pub fn all(&self, now: Duration) -> impl Iterator<Item = JobView> {
        let active = self
            .active
            .values()
            .map(move |job| job.view(job.state(), now));
        active.chain(self.finished.iter().cloned())
    }

    pub fn is_active(&self, id: JobId) -> bool {
        self.active.contains_key(&id)
    }

    pub fn find(&self, id: JobId, now: Duration) -> Result<JobView, Refusal> {
        if let Some(entry) = self.active.get(&id) {
            return Ok(entry.view(entry.state(), now));
        }
        let finished = self.finished.iter().find(|told| told.job.id == id);
        finished.cloned().ok_or_else(|| self.why_missing(id))
    }

    /// «Не было такой» и «уже не помню, чем кончилась» — разные ответы.
    fn why_missing(&self, id: JobId) -> Refusal {
        if (1..=self.last).contains(&id.0) {
            Refusal::new(RefusalCode::OutcomeUnknown).because(reasons::JOB_FORGOTTEN)
        } else {
            Refusal::new(RefusalCode::NotFound)
        }
        .with("job", id.0)
    }

    /// С какого времени у клиента нет незаконченных работ. `None` — есть.
    pub fn free_since(&self, client: ClientId) -> Option<Duration> {
        match self.loads.get(&client) {
            None => Some(Duration::ZERO),
            Some(load) if load.unfinished == 0 => Some(load.last_ended),
            Some(_) => None,
        }
    }

    /// Берут ли ещё такую работу. Программа могла начать заканчивать, пока заказ составляли: принятое тогда не сделал бы никто.
    pub fn admits(
        &self,
        order: &JobOrder,
        of: Option<&Standing>,
        limits: &QueueLimits,
    ) -> Result<(), Refusal> {
        if let Some(why) = self.unserved.get(&order.kind) {
            return Err(why.refusal());
        }
        self.has_room(of, limits)
    }

    /// Делать такое сейчас некому: стоящее в очереди кончается этим отказом, и новому отвечают им же. Начатое не трогают.
    pub fn turn_away(&mut self, kinds: &[&str], why: &Refusal, now: Duration) {
        for kind in kinds {
            let known = self.unserved.entry((*kind).to_owned());
            known.or_insert_with(|| Unserved::ForNow(why.clone()));
        }
        let waiting = self.active.values().filter(|job| job.is_queued());
        let waiting = waiting.filter(|job| kinds.contains(&job.order.kind.as_str()));
        let waiting: Vec<JobId> = waiting.map(|job| job.id).collect();
        for id in waiting {
            let refusal = why.clone();
            self.settle(id, JobState::Failed { refusal }, now);
        }
    }

    /// Исполнители вернулись. Программе, которая заканчивает, это уже не поможет.
    pub fn take_again(&mut self, kinds: &[&str]) {
        self.unserved.retain(|kind, why| {
            matches!(why, Unserved::ForGood) || !kinds.contains(&kind.as_str())
        });
    }

    /// Исполнителей этих видов больше не будет.
    pub fn close(&mut self, kinds: &[&str], now: Duration) {
        let closed = kinds.iter().map(|kind| (*kind).to_owned());
        self.unserved
            .extend(closed.map(|kind| (kind, Unserved::ForGood)));
        self.stop_where(now, |job| {
            kinds.contains(&job.kind).then_some(JobState::Cancelled)
        });
    }

    /// Поместится ли ещё одна работа этого коннектора; `None` — самого ядра. Общего предела нет: иначе чужие
    /// работы вытеснили бы из очереди работы окна.
    fn has_room(&self, of: Option<&Standing>, limits: &QueueLimits) -> Result<(), Refusal> {
        let most = match of {
            Some(_) => limits.waiting_per_connector,
            None => limits.waiting_from_kernel,
        };
        let is_his = |job: &&Entry| {
            let standing = job.customer.as_ref().map(|customer| &customer.standing);
            standing == of && job.is_queued()
        };
        let waiting = self.active.values().filter(is_his);
        if waiting.count() < most {
            return Ok(());
        }
        Err(Refusal::new(RefusalCode::Busy)
            .because(reasons::JOB_QUEUE_FULL)
            .with("most", most))
    }

    /// Чего из названного ещё ждать. Проверяется до прав: отказ не должен тратить разрешение «один раз».
    pub fn unfinished(&self, after: &[JobId]) -> Result<BTreeSet<JobId>, Refusal> {
        let mut waits_for = BTreeSet::new();
        for id in after {
            if self.active.contains_key(id) {
                waits_for.insert(*id);
                continue;
            }
            match self.finished.iter().find(|told| told.job.id == *id) {
                Some(told) if matches!(told.job.state, JobState::Done { .. }) => {}
                Some(_) => return Err(dependency_failed(*id)),
                None => return Err(self.why_missing(*id)),
            }
        }
        Ok(waits_for)
    }

    /// `stop` — знак остановки: заказчик, который может передумать раньше, чем узнает номер, завёл его сам.
    pub fn add(
        &mut self,
        (order, stop): (JobOrder, StopFlag),
        customer: Option<Customer>,
        permit: Option<Permit>,
        waits_for: BTreeSet<JobId>,
        now: Duration,
    ) -> JobId {
        self.last += 1;
        let id = JobId(self.last);
        self.hurry(&waits_for, order.priority, customer.as_ref(), now);
        if let Some(customer) = &customer {
            self.loads.entry(customer.client).or_default().unfinished += 1;
        }
        let entry = Entry::new(id, (order, stop.0), customer, permit, waits_for);
        self.changes.push(entry.view(entry.state(), now));
        let is_recalled = entry.signal.is_stopped();
        if !is_recalled && entry.is_ready() {
            self.executors.ring(&entry.order.kind);
        }
        self.active.insert(id, entry);
        if is_recalled {
            // Передумали, пока просьбу составляли: такой работы не увидит ни один исполнитель.
            self.settle(id, JobState::Cancelled, now);
        }
        id
    }

    /// Работа, которая вышла из просьбы с этим знаком.
    pub fn signed(&self, stop: &StopFlag) -> Option<JobId> {
        let mut active = self.active.values();
        let own = active.find(|job| Arc::ptr_eq(&job.signal, &stop.0));
        own.map(|job| job.id)
    }

    /// К праву, по которому работу заказали, прибавилось ещё: она дошла до файла, и её туда пустили.
    pub fn add_permits(&mut self, run: &JobRun, permits: Vec<Permit>) {
        if let Some(entry) = self.entry_of(run) {
            let own = entry.permit.take().into_iter();
            entry.permit = Permit::of_all(own.chain(permits).collect());
        }
    }

    /// Этот файл работа сделала сама, и назвать его в правке она вправе.
    pub fn add_own_file(&mut self, run: &JobRun, file: PathBuf) {
        if let Some(entry) = self.entry_of(run) {
            entry.own_files.push(file);
        }
    }

    /// Готовое пора ставить на место. Обратно этого уже не взять, поэтому входы сверяют сейчас, а не в конце. Право отдельно не спрашивают:
    /// отобрали его — остановлена и работа. Отказ — чем она кончится.
    pub fn begin_publishing(
        &mut self,
        run: &JobRun,
        current: Inputs<'_>,
        now: Duration,
    ) -> Result<(), NotPublished> {
        let entry = self.entry_of(run).filter(|entry| entry.is_open());
        let entry = entry.ok_or(NotPublished::Stopped)?;
        if !current.are_still(&entry.order.versions) {
            return Err(NotPublished::Outdated);
        }
        let progress = match entry.stage {
            Stage::Running { progress } => progress,
            _ => None,
        };
        let then = None;
        let begun = entry.shift(Stage::Publishing { progress, then }, now);
        begun.map_err(|WrongStep| NotPublished::Stopped)?;
        let told = entry.view(entry.state(), now);
        self.changes.push(told);
        // Смотрителю пора считать время: диск может зависнуть и на переезде.
        self.for_overseers.ring();
        Ok(())
    }

    /// Часть готового на месте. Дальше работа продолжается, а если за это время ей велели остановиться — останавливается теперь.
    pub fn end_publishing(&mut self, run: &JobRun, now: Duration) {
        let Some(entry) = self.entry_of(run) else {
            return;
        };
        let Stage::Publishing { progress, then } = entry.stage.clone() else {
            return;
        };
        let next = then.map_or(Stage::Running { progress }, |then| Stage::Stopping { then });
        let moved = entry.shift(next, now);
        debug_assert!(moved.is_ok(), "переезд кончается всегда");
        let told = entry.view(entry.state(), now);
        self.changes.push(told);
    }

    /// Срочная работа не должна ждать, пока до её основы дойдёт очередь фоновых. Чужую основу гость не торопит:
    /// порядок чужих работ не его дело.
    fn hurry(
        &mut self,
        wanted: &BTreeSet<JobId>,
        priority: Priority,
        by: Option<&Customer>,
        now: Duration,
    ) {
        let mut wanted: Vec<JobId> = wanted.iter().copied().collect();
        while let Some(id) = wanted.pop() {
            let Some(entry) = self.active.get_mut(&id) else {
                continue;
            };
            let is_allowed = by.is_none_or(|customer| customer.may_hurry(entry.owner()));
            if is_allowed && entry.order.priority < priority {
                entry.order.priority = priority;
                self.changes.push(entry.view(entry.state(), now));
                wanted.extend(&entry.waits_for);
            }
        }
    }

    /// Следующая работа для исполнителя, который умеет `kinds`.
    pub fn start_next(
        &mut self,
        kinds: &[&str],
        limits: &QueueLimits,
        now: Duration,
    ) -> Option<JobRun> {
        let suits = |job: &&Entry| job.is_ready() && kinds.contains(&job.order.kind.as_str());
        let is_background = |job: &Entry| job.order.priority == Priority::Background;
        let ready: Vec<&Entry> = self.active.values().filter(suits).collect();
        let turn = limits.background_turn.get();
        let is_background_turn = ready
            .iter()
            .any(|job| is_background(job) && job.passed_over >= turn);
        let chosen = ready
            .iter()
            .filter(|job| !is_background_turn || is_background(job))
            .min_by_key(|job| {
                let served = self.last_served(job.customer.as_ref());
                (std::cmp::Reverse(job.order.priority), served, job.id)
            })?;
        let (chosen, priority) = (chosen.id, chosen.order.priority);
        let background: Vec<JobId> = ready
            .iter()
            .filter(|job| is_background(job))
            .map(|job| job.id)
            .collect();
        for id in background {
            if let Some(job) = self.active.get_mut(&id) {
                job.passed_over = match priority {
                    Priority::Interactive => job.passed_over.saturating_add(1),
                    // Одна из них дождалась: остальные снова уступают срочным.
                    Priority::Background | Priority::Idle => 0,
                };
            }
        }
        self.start(chosen, now).ok()
    }

    fn last_served(&self, customer: Option<&Customer>) -> u64 {
        match customer {
            Some(customer) => self.served.get(&customer.standing).copied().unwrap_or(0),
            None => self.kernel_served,
        }
    }

    pub fn start(&mut self, id: JobId, now: Duration) -> Result<JobRun, Refusal> {
        let Some(entry) = self.active.get_mut(&id) else {
            return Err(self.why_not_active(id));
        };
        if !entry.waits_for.is_empty() {
            return Err(Refusal::new(RefusalCode::NotReady)
                .because(reasons::JOB_NOT_READY)
                .with("job", id.0));
        }
        entry
            .shift(Stage::Running { progress: None }, now)
            .map_err(|WrongStep| wrong_state(id))?;
        entry.told_at = now;
        self.turns += 1;
        match &entry.customer {
            Some(customer) => {
                self.served.insert(customer.standing.clone(), self.turns);
            }
            None => self.kernel_served = self.turns,
        }
        self.changes.push(entry.view(entry.state(), now));
        Ok(JobRun {
            id,
            kind: entry.order.kind.clone(),
            input: entry.order.input,
            versions: entry.order.versions.clone(),
            limits: entry.order.limits,
            errand: entry.order.errand.take(),
            signal: Arc::clone(&entry.signal),
            for_overseers: self.for_overseers.clone(),
            for_tick: self.for_tick.clone(),
            is_settled: false,
        })
    }

    fn why_not_active(&self, id: JobId) -> Refusal {
        if self.finished.iter().any(|told| told.job.id == id) {
            return Refusal::new(RefusalCode::NotAllowedHere)
                .because(reasons::JOB_IS_OVER)
                .with("job", id.0);
        }
        self.why_missing(id)
    }

    pub fn report(&mut self, run: &JobRun, report: Report, limits: &QueueLimits, now: Duration) {
        let Some(entry) = self.entry_of(run) else {
            return;
        };
        let most = entry.order.limits.memory_bytes;
        entry.memory_bytes = entry.memory_bytes.max(report.memory_bytes);
        let progress = report
            .progress
            .filter(|share| share.is_finite())
            .map(|share| share.clamp(0.0, 1.0));
        // На паузе и при остановке доля уже ни о чём не говорит.
        if matches!(entry.stage, Stage::Running { .. })
            && entry.shift(Stage::Running { progress }, now).is_ok()
        {
            let tell_at = entry.told_at.saturating_add(limits.progress_every);
            entry.tell_at = Some(tell_at);
            let word = entry.word_due(now);
            self.changes.extend(word);
        }
        if most.is_some_and(|most| report.memory_bytes > most) {
            let refusal = over_limit(reasons::JOB_MEMORY_LIMIT, most);
            self.stop(run.id, JobState::Failed { refusal }, now);
        }
    }

    pub fn pause(&mut self, run: &JobRun, now: Duration) -> Result<(), Refusal> {
        self.shift(run, Stage::Paused, now)
    }

    pub fn resume(&mut self, run: &JobRun, now: Duration) -> Result<(), Refusal> {
        let entry = self.entry_of(run);
        if entry.is_some_and(|entry| entry.stage != Stage::Paused) {
            return Err(wrong_state(run.id));
        }
        self.shift(run, Stage::Running { progress: None }, now)
    }

    fn shift(&mut self, run: &JobRun, next: Stage, now: Duration) -> Result<(), Refusal> {
        let Some(entry) = self.entry_of(run) else {
            return Err(self.why_not_active(run.id));
        };
        entry
            .shift(next, now)
            .map_err(|WrongStep| wrong_state(run.id))?;
        let told = entry.view(entry.state(), now);
        self.changes.push(told);
        Ok(())
    }

    /// Работа в руках у этого исполнителя. Работа с тем же номером из закрытой сессии — не она: её результат
    /// сюда не относится.
    fn entry_of(&mut self, run: &JobRun) -> Option<&mut Entry> {
        let entry = self.active.get_mut(&run.id)?;
        Arc::ptr_eq(&entry.signal, &run.signal).then_some(entry)
    }

    pub fn cancel(&mut self, id: JobId, now: Duration) -> Result<(), Refusal> {
        let Some(entry) = self.active.get(&id) else {
            return Err(self.why_not_active(id));
        };
        if !entry.order.can_cancel {
            return Err(Refusal::new(RefusalCode::NotAllowedHere)
                .because(reasons::JOB_NOT_CANCELLABLE)
                .with("job", id.0));
        }
        self.stop(id, JobState::Cancelled, now);
        Ok(())
    }

    /// Работа в руках у этого исполнителя, если результат ещё ждут. `None` — её уже велено остановить, или она из другой сессии.
    pub fn expected(&mut self, run: &JobRun) -> Option<Expected> {
        let entry = self.entry_of(run)?;
        entry.is_open().then(|| Expected {
            customer: entry.customer.clone(),
            permit: entry.permit.clone(),
            operation: entry.order.operation.clone(),
            own_files: entry.own_files.clone(),
        })
    }

    /// Останавливает всё, что подошло под `which`. `then` — чем такая работа кончится.
    pub fn stop_where(
        &mut self,
        now: Duration,
        which: impl Fn(&Stoppable<'_>) -> Option<JobState>,
    ) {
        let ending = |entry: &Entry| {
            let stoppable = Stoppable {
                kind: &entry.order.kind,
                owner: entry.owner(),
                when_client_leaves: entry.order.when_client_leaves,
                permit: entry.permit.as_ref(),
                input: entry.order.input,
                versions: &entry.order.versions,
                result: entry.order.result,
            };
            which(&stoppable).map(|then| (entry.id, then))
        };
        let stopped: Vec<(JobId, JobState)> = self.active.values().filter_map(ending).collect();
        for (id, then) in stopped {
            self.stop(id, then, now);
        }
    }

    /// Стоящая в очереди кончается сразу, идущая — когда исполнитель подтвердит, а та, что ставит готовое на место, — когда поставит. Первая
    /// причина остаётся.
    fn stop(&mut self, id: JobId, then: JobState, now: Duration) {
        let Some(entry) = self.active.get_mut(&id) else {
            return;
        };
        if entry.is_queued() {
            self.settle(id, then, now);
            return;
        }
        let is_later = entry.stop_after_publishing(then.clone());
        if is_later || entry.shift(Stage::Stopping { then }, now).is_ok() {
            self.changes.push(entry.view(entry.state(), now));
            // Исполнитель узнаёт сразу: иначе он успел бы записать файл, право на который уже отозвали.
            self.executors.ring(&entry.order.kind);
            self.for_overseers.ring();
        }
    }

    /// `permitted` — действует ли ещё право, по которому работу заказали.
    pub fn finish(
        &mut self,
        mut run: JobRun,
        outcome: Outcome,
        current: Inputs<'_>,
        permitted: impl FnOnce(&Permit) -> Result<(), Refusal>,
        now: Duration,
    ) -> Settled {
        run.is_settled = true;
        let Some(entry) = self.entry_of(&run) else {
            return Settled::Stopped;
        };
        let is_current = current.are_still(&entry.order.versions);
        let still_permitted = entry.permit.as_ref().map_or(Ok(()), permitted);
        let is_fact = entry.order.result == ResultIs::OnItsOwn;
        let (state, settled) = match (&entry.stage, outcome, still_permitted) {
            (_, Outcome::Done(result), _) if is_fact => {
                (JobState::Done { result }, Settled::Accepted)
            }
            // Всё сверили раньше, чем ставить на место, и обратно этого не взять.
            (Stage::Publishing { .. }, Outcome::Done(result), _) => {
                (JobState::Done { result }, Settled::Accepted)
            }
            (
                Stage::Stopping { then }
                | Stage::Publishing {
                    then: Some(then), ..
                },
                ..,
            ) => {
                let settled = match then {
                    // Остановили её как раз потому, что считать стало не о чем.
                    JobState::Outdated => Settled::Outdated,
                    _ => Settled::Stopped,
                };
                (then.clone(), settled)
            }
            (_, Outcome::Stopped, _) => (JobState::Cancelled, Settled::Stopped),
            (_, Outcome::Failed(refusal), _) | (_, Outcome::Done(_), Err(refusal)) => {
                (JobState::Failed { refusal }, Settled::Failed)
            }
            (_, Outcome::Done(_), Ok(())) if !is_current => (JobState::Outdated, Settled::Outdated),
            (_, Outcome::Done(result), Ok(())) => (JobState::Done { result }, Settled::Accepted),
        };
        self.settle(run.id, state, now);
        settled
    }

    /// Записывает итог и разбирается с теми, кто его ждал.
    fn settle(&mut self, id: JobId, state: JobState, now: Duration) {
        let mut ended = vec![(id, state)];
        while let Some((id, state)) = ended.pop() {
            let Some(mut entry) = self.active.remove(&id) else {
                continue;
            };
            self.unstarted.extend(entry.order.errand.take());
            let customer = entry.owner();
            if let Some(load) = customer.and_then(|client| self.loads.get_mut(&client)) {
                load.unfinished -= 1;
                load.last_ended = now;
            }
            let is_done = matches!(state, JobState::Done { .. });
            let told = entry.view(state, now);
            self.changes.push(told.clone());
            self.finished.push_back(told);
            for waiting in self.active.values_mut() {
                if !waiting.waits_for.remove(&id) {
                    continue;
                }
                if !is_done {
                    let refusal = dependency_failed(id);
                    ended.push((waiting.id, JobState::Failed { refusal }));
                } else if waiting.is_ready() {
                    self.executors.ring(&waiting.order.kind);
                }
            }
        }
    }

    /// Исполнителю велено остановиться, а он не отвечает: диск завис и держит чтение. Больше его не ждут, и работа кончается тем, чем
    /// должна была. Отзовётся позже — сдавать ему уже нечего, и флаг скажет, что дальше делать незачем.
    pub fn stop_waiting_for(&mut self, id: JobId, now: Duration) {
        let Some(entry) = self.active.get(&id) else {
            return;
        };
        let state = match &entry.stage {
            Stage::Stopping { then } => then.clone(),
            // Доехало ли готовое до места, не скажет никто: завис сам диск.
            Stage::Publishing { .. } => JobState::Failed {
                refusal: Refusal::new(RefusalCode::OutcomeUnknown)
                    .because(reasons::JOB_EXECUTOR_LOST),
            },
            // Расчёт остановил сам исполнитель: увидел, что вход устарел.
            _ if entry.signal.is_stopped() => JobState::Outdated,
            _ => return,
        };
        entry.signal.stop();
        self.settle(id, state, now);
    }

    /// Останавливает просрочивших и замолчавших, закрывает брошенные и говорит о доле тех, о ком промолчали.
    pub fn check_on_executors(&mut self, now: Duration) {
        let mut overdue = Vec::new();
        let mut lost = Vec::new();
        for entry in self.active.values_mut() {
            if entry.signal.is_lost() {
                let refusal = Refusal::new(RefusalCode::Failed).because(reasons::JOB_EXECUTOR_LOST);
                lost.push(match &entry.stage {
                    Stage::Stopping { then } => (entry.id, then.clone()),
                    _ => (entry.id, JobState::Failed { refusal }),
                });
            } else if entry.deadline(now).is_some_and(|deadline| deadline <= now) {
                let most = entry.order.limits.run_ms;
                overdue.push((entry.id, over_limit(reasons::JOB_TIME_LIMIT, most)));
            } else if let Some(silent) = entry.overdue_silence(now) {
                overdue.push((entry.id, too_silent(silent)));
            }
        }
        let words = self.active.values_mut();
        self.changes
            .extend(words.filter_map(|entry| entry.word_due(now)));
        for (id, state) in lost {
            self.settle(id, state, now);
        }
        for (id, refusal) in overdue {
            self.stop(id, JobState::Failed { refusal }, now);
        }
    }

    pub fn forget_finished(&mut self, most: usize) {
        while self.finished.len() > most {
            self.finished.pop_front();
        }
    }

    pub fn forget_client(&mut self, client: ClientId) {
        self.loads.remove(&client);
    }

    /// Когда прийти в следующий раз: вышло время работы, пора сказать о её доле или прислушаться к ней. Пропавшего исполнителя ждать нечего: его работу пора закрыть
    /// сейчас же.
    pub fn next_deadline(&self, now: Duration) -> Option<Duration> {
        let deadlines = self.active.values().filter_map(|entry| {
            if entry.signal.is_lost() {
                Some(now)
            } else {
                let due = [entry.deadline(now), entry.tell_at, entry.listen_at()];
                due.into_iter().flatten().min()
            }
        });
        deadlines.min()
    }
}

/// Ядра больше нет: результаты сдавать некому, и считать незачем.
impl Drop for Jobs {
    fn drop(&mut self) {
        for entry in self.active.values() {
            entry.signal.stop();
        }
    }
}

/// Почему готовое не встанет на место.
#[derive(Clone, Debug, PartialEq)]
pub enum NotPublished {
    /// Работу остановили, или её уже не ждут.
    Stopped,
    /// Вход стал другим: сделано не то, что теперь нужно.
    Outdated,
    /// Не вышло: диск не записал, документ не стоял на месте или упала сама служба.
    Refused(Refusal),
}

/// Кто ждёт результата работы и на каком праве.
pub(crate) struct Expected {
    /// `None` — работу завело само ядро.
    pub customer: Option<Customer>,
    pub permit: Option<Permit>,
    /// Просьба, которой её заказали.
    pub operation: Option<OperationId>,
    /// Файлы, которые она сделала сама.
    pub own_files: Vec<PathBuf>,
}

/// Работа глазами того, кто решает, останавливать ли её.
pub(crate) struct Stoppable<'a> {
    pub kind: &'a str,
    pub owner: Option<ClientId>,
    pub when_client_leaves: WhenClientLeaves,
    pub permit: Option<&'a Permit>,
    /// Документ, для которого она считает.
    pub input: Option<JobInput>,
    pub versions: &'a InputVersions,
    pub result: ResultIs,
}

fn wrong_state(id: JobId) -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere)
        .because(reasons::JOB_WRONG_STATE)
        .with("job", id.0)
}

fn dependency_failed(id: JobId) -> Refusal {
    Refusal::new(RefusalCode::Failed)
        .because(reasons::JOB_DEPENDENCY_FAILED)
        .with("job", id.0)
}

fn too_silent(silent: Duration) -> Refusal {
    Refusal::new(RefusalCode::Failed)
        .because(reasons::JOB_SILENT)
        .with("seconds", silent.as_secs().max(1))
}

fn over_limit(reason: &str, most: Option<u64>) -> Refusal {
    Refusal::new(RefusalCode::Failed)
        .because(reason)
        .with("most", most)
}
