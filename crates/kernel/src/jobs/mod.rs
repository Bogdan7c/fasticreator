//! Реестр работ. Он помнит, что заказано и чем кончилось; считают исполнители — столы, помощники, нейросети.
mod calls;
mod customer;
mod entry;
mod errand;
mod order;
mod overdue;
mod own;
mod publishing;
mod run;
mod series;

pub use errand::{Errand, Over, Taken};
pub use order::{
    AS_NEW, InSeries, JobOrder, JobSeries, REPLACED, ResultIs, SPARED, WhenClientLeaves,
    target_among,
};
pub use overdue::{Overdue, Unawaited};
pub use own::{Ending, OwnJob};
pub use publishing::NotPublished;
pub use run::{JobRun, Moving, Pulse, StopFlag};
pub use series::SeriesLook;

pub(crate) use customer::Customer;
pub(crate) use order::{Inputs, PROJECT_INPUT};
pub(crate) use publishing::Expected;

use crate::{
    ProjectTurn,
    bell::{Bell, Ear},
    clients::Standing,
    limits::QueueLimits,
    reasons,
    rights::Permit,
    session::Requester,
};
use calls::Calls;
use customer::Load;
use entry::{Entry, Stage, WrongStep};
use overdue::over_limit;
use protocol::{ClientId, Job, JobId, JobInput, JobState, Priority, Refusal, RefusalCode, Value};
use series::OrderNumber;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
    time::Duration,
};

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
    pub order: OrderNumber,
    pub permit: Option<Permit>,
}

pub(crate) struct Jobs {
    active: BTreeMap<JobId, Entry>,
    finished: VecDeque<JobView>,
    /// Из каких заказов кончившиеся: помнят столько заказов, а не работ.
    finished_orders: BTreeSet<OrderNumber>,
    last: u64,
    /// С какого номера начат счёт этого запуска: всё до него и он сам здесь не выдавались.
    counted_from: u64,
    /// Когда коннектор обслужили в последний раз: сотня работ одного не держит остальных.
    served: BTreeMap<Standing, u64>,
    kernel_served: u64,
    /// То же у заказов из нескольких работ: сотня файлов одного заказа не держит следующую просьбу того же заказчика.
    series_served: BTreeMap<OrderNumber, u64>,
    turns: u64,
    loads: BTreeMap<ClientId, Load>,
    /// О чём ещё не рассказано событием.
    changes: Vec<JobView>,
    /// Поручения, которых исполнитель так и не взял.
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
            finished_orders: BTreeSet::new(),
            last: 0,
            counted_from: 0,
            served: BTreeMap::new(),
            kernel_served: 0,
            series_served: BTreeMap::new(),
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

    /// Незаконченные работы этих видов в том порядке, в каком их завели.
    pub fn unfinished_of(&self, kinds: &[&str], now: Duration) -> impl Iterator<Item = Job> {
        let own = self.active.values();
        let own = own.filter(|job| kinds.contains(&job.order.kind.as_str()));
        own.map(move |job| job.view(job.state(), now).job)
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
        if id.0 > self.counted_from && id.0 <= self.last {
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
        self.serves(&order.kind)?;
        self.has_room(of, limits)
    }

    /// Есть ли кому делать такие работы.
    fn serves(&self, kind: &str) -> Result<(), Refusal> {
        let unserved = self.unserved.get(kind);
        unserved.map_or(Ok(()), |why| Err(why.refusal()))
    }

    /// Делать такое сейчас некому: стоящее в очереди кончается этим отказом, и новому отвечают им же. Начатое не трогают.
    pub fn turn_away(&mut self, kinds: &[&str], why: &Refusal, now: Duration) {
        for kind in kinds {
            let known = self.unserved.entry((*kind).to_owned());
            known.or_insert_with(|| Unserved::ForNow(why.clone()));
        }
        let waiting = self.active.values().rev().filter(|job| job.is_queued());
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

    /// Поместится ли ещё один заказ этого коннектора; `None` — самого ядра. Общего предела нет: иначе чужие
    /// работы вытеснили бы из очереди работы окна. Считают заказы, а не работы: триста файлов, которые перетащили разом, — одна просьба.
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
        let waiting: BTreeSet<OrderNumber> = waiting.map(Entry::order_number).collect();
        if waiting.len() < most {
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

    /// Считает дальше с `number`. Зовут до первой работы.
    pub fn count_from(&mut self, number: u64) {
        self.last = number;
        self.counted_from = number;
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
        let id = self.next_number();
        let entry = Entry::new(id, (order, stop.0), customer, permit, waits_for);
        self.enter(entry, now);
        id
    }

    const fn next_number(&mut self) -> JobId {
        self.last += 1;
        JobId(self.last)
    }

    /// Ставит работу в очередь.
    fn enter(&mut self, entry: Entry, now: Duration) {
        let id = entry.id;
        let (priority, customer) = (entry.order.priority, entry.customer.as_ref());
        self.hurry(&entry.waits_for, priority, customer, now);
        if let Some(customer) = customer {
            self.loads.entry(customer.client).or_default().unfinished += 1;
        }
        self.changes.push(entry.view(entry.state(), now));
        for base in &entry.waits_for {
            if let Some(base) = self.active.get_mut(base) {
                base.awaited_by.push(id);
            }
        }
        let is_recalled = entry.signal.is_stopped();
        if !is_recalled && entry.is_ready() {
            self.executors.ring(&entry.order.kind);
        }
        if let Some(errand) = entry.order.errand.as_ref().filter(|_| !is_recalled) {
            errand.is_taken();
        }
        self.active.insert(id, entry);
        if is_recalled {
            // Передумали, пока просьбу составляли: такой работы не увидит ни один исполнитель.
            self.settle(id, JobState::Cancelled, now);
        }
    }

    /// К праву, по которому работу заказали, прибавилось ещё: она дошла до файла, и её туда пустили.
    pub fn add_permits(&mut self, run: &JobRun, permits: Vec<Permit>) {
        if let Some(entry) = self.entry_of(run) {
            let own = entry.permit.take().into_iter();
            entry.permit = Permit::of_all(own.chain(permits).collect());
        }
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
                let series = self.series_served.get(&job.order_number());
                let series = series.copied().unwrap_or(0);
                (
                    std::cmp::Reverse(job.order.priority),
                    served,
                    series,
                    job.id,
                )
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
        if let Some(series) = &entry.series {
            self.series_served.insert(series.number, self.turns);
        }
        self.changes.push(entry.view(entry.state(), now));
        Ok(JobRun {
            id,
            kind: entry.order.kind.clone(),
            input: entry.order.input,
            versions: entry.order.versions.clone(),
            project: entry.order.project,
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

    /// На каких правах идёт эта работа. `None` — прав она не требовала, или её уже нет.
    pub(crate) fn permit_of(&mut self, run: &JobRun) -> Option<Permit> {
        self.entry_of(run)?.permit.clone()
    }

    /// Для кого идёт эта работа: заказчик или программа, по чьей прежней просьбе служба продолжает сама. Заказчика ядро могло уже забыть, а кем он был, работа помнит.
    /// `None` — служба взялась сама, или работы уже нет.
    pub(crate) fn customer_of(&mut self, run: &JobRun) -> Option<(ClientId, Requester)> {
        let entry = self.entry_of(run)?;
        if let Some(customer) = &entry.customer {
            let requester = match customer.standing {
                Standing::Owner => Requester::Owner,
                Standing::Guest(_) => Requester::Program,
            };
            return Some((customer.client, requester));
        }
        // Заказчика нет, а право есть: разрешение дела бывает только у программы, своё у хозяина не отбирают.
        let permit = entry.permit.as_ref()?;
        Some((permit.client(), Requester::Program))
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

    /// Программа передумала о своей работе: спрашивать, можно ли её отменять, незачем.
    pub fn recall(&mut self, id: JobId, now: Duration) {
        self.stop(id, JobState::Cancelled, now);
    }

    /// Останавливает всё, что подошло под `which`, от последней к первой: сначала тех, кто ждёт, иначе они кончились бы не этим, а неудачей соседа. Ответ `which` — чем
    /// такая работа кончится.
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
                project: entry.order.project,
                result: entry.order.result,
            };
            which(&stoppable).map(|then| (entry.id, then))
        };
        let active = self.active.values().rev();
        let stopped: Vec<(JobId, JobState)> = active.filter_map(ending).collect();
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
        // Исполнитель мог кончить, так и не взяв поручения.
        self.unstarted.extend(run.errand.take());
        let Some(entry) = self.entry_of(&run) else {
            return Settled::Stopped;
        };
        let is_current = current.are_still(&entry.order);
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
            if let Some(ending) = Ending::of(&state) {
                entry.signal.end(ending);
            }
            if let Some(over) = &entry.over {
                over.mark();
            }
            let told = entry.view(state, now);
            self.changes.push(told.clone());
            let order = told.order;
            self.finished.push_back(told);
            self.finished_orders.insert(order);
            if entry.series.is_some() && !self.is_going(order) {
                self.series_served.remove(&order);
            }
            for waiting in std::mem::take(&mut entry.awaited_by) {
                // Ждавшей могли уже и сами велеть остановиться.
                let Some(waiting) = self.active.get_mut(&waiting) else {
                    continue;
                };
                waiting.waits_for.remove(&id);
                if !is_done {
                    let refusal = dependency_failed(id);
                    ended.push((waiting.id, JobState::Failed { refusal }));
                } else if waiting.is_ready() {
                    self.executors.ring(&waiting.order.kind);
                }
            }
        }
    }

    /// Есть ли у этого заказа незаконченные работы. Номера у них идут подряд, с номера самого заказа, поэтому хватает первой, какая осталась.
    fn is_going(&self, order: OrderNumber) -> bool {
        let next = self.active.range(order.0..).next();
        next.is_some_and(|(_, job)| job.order_number() == order)
    }

    pub fn forget_client(&mut self, client: ClientId) {
        self.loads.remove(&client);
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

/// Работа глазами того, кто решает, останавливать ли её.
pub(crate) struct Stoppable<'a> {
    pub kind: &'a str,
    pub owner: Option<ClientId>,
    pub when_client_leaves: WhenClientLeaves,
    pub permit: Option<&'a Permit>,
    /// Документ, для которого она считает.
    pub input: Option<JobInput>,
    /// Проект, для которого она считает.
    pub project: Option<ProjectTurn>,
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
