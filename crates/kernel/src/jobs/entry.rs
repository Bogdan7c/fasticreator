//! Одна незаконченная работа: состояние и допустимые переходы.
use super::{
    Customer, Errand, JobOrder, JobView, Over, WhenClientLeaves,
    run::Signal,
    series::{Membership, OrderNumber},
};
use crate::rights::Permit;
use protocol::{ClientId, Job, JobCost, JobId, JobState};
use std::{collections::BTreeSet, path::PathBuf, sync::Arc, time::Duration};

pub(super) struct Entry {
    pub id: JobId,
    pub order: JobOrder,
    /// `None` — завело само ядро.
    pub customer: Option<Customer>,
    /// `None` — работа в своём заказе одна.
    pub series: Option<Membership>,
    /// По какому праву заказана: отозвали право — остановлена и работа.
    pub permit: Option<Permit>,
    pub stage: Stage,
    /// Работы, которых она ещё ждёт.
    pub waits_for: BTreeSet<JobId>,
    /// Работы, которые ждут её. Кончилась — идут прямо к ним, а не перебирают всю очередь.
    pub awaited_by: Vec<JobId>,
    /// Сколько раз вперёд прошла срочная.
    pub passed_over: u32,
    pub signal: Arc<Signal>,
    /// Где заказчик ждёт отметки о конце.
    pub over: Option<Over>,
    /// Счёт до последней паузы.
    ran: Duration,
    running_since: Option<Duration>,
    pub memory_bytes: u64,
    /// Когда о доле рассказывали в последний раз.
    pub told_at: Duration,
    /// Когда рассказать о доле, о которой промолчали: говорить было рано. Новых вестей от исполнителя может и не быть.
    pub tell_at: Option<Duration>,
    heard: Heard,
    /// Готовое принесли, а взять его пока не могут: занята рука заказчика. Молчит теперь не исполнитель.
    awaits_customer: bool,
    /// Файлы, которые работа сделала сама: права на них у заказчика не спрашивают.
    pub own_files: Vec<PathBuf>,
}

/// Когда исполнитель подавал признаки жизни.
#[derive(Clone, Copy, Debug, Default)]
struct Heard {
    /// Сколько их насчитали.
    beats: u64,
    at: Duration,
    /// Когда считали в последний раз. Сам признак ядра не зовёт: их бывают тысячи в секунду.
    looked_at: Duration,
}

/// Столько раз за срок прислушиваются. Не настройка: зависшего замечают позже срока не больше чем на такую его часть.
const LOOKS_PER_SILENCE: u32 = 4;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Stage {
    Queued,
    Running {
        progress: Option<f32>,
    },
    Paused,
    /// Ставит готовое на место. Велели остановиться — запоминают: начатый переезд кончится, а остального не сделают.
    Publishing {
        progress: Option<f32>,
        then: Option<JobState>,
    },
    /// Чем она кончится, когда исполнитель подтвердит остановку.
    Stopping {
        then: JobState,
    },
}

impl Stage {
    /// Куда можно перейти отсюда. Закончить можно из любого состояния, но это уже не этап, а итог.
    fn may_become(&self, next: &Self) -> bool {
        matches!(
            (self, next),
            (Self::Queued, Self::Running { .. })
                | (Self::Running { .. }, Self::Running { .. } | Self::Paused)
                | (Self::Paused, Self::Running { .. })
                | (
                    Self::Publishing { .. },
                    Self::Running { .. } | Self::Stopping { .. }
                )
                | (
                    Self::Running { .. } | Self::Paused,
                    Self::Stopping { .. } | Self::Publishing { .. }
                )
        )
    }
}

/// Из этого состояния так не ходят.
pub(super) struct WrongStep;

impl Entry {
    pub fn new(
        id: JobId,
        (order, signal): (JobOrder, Arc<Signal>),
        customer: Option<Customer>,
        permit: Option<Permit>,
        waits_for: BTreeSet<JobId>,
    ) -> Self {
        Self {
            id,
            signal,
            over: order.errand.as_ref().and_then(Errand::over),
            order,
            customer,
            series: None,
            permit,
            stage: Stage::Queued,
            waits_for,
            awaited_by: Vec::new(),
            passed_over: 0,
            ran: Duration::ZERO,
            running_since: None,
            memory_bytes: 0,
            told_at: Duration::ZERO,
            tell_at: None,
            heard: Heard::default(),
            awaits_customer: false,
            own_files: Vec::new(),
        }
    }

    /// Из какого она заказа.
    pub fn order_number(&self) -> OrderNumber {
        let series = self.series.as_ref();
        series.map_or(OrderNumber(self.id), |series| series.number)
    }

    pub fn owner(&self) -> Option<ClientId> {
        self.customer.as_ref().map(|customer| customer.client)
    }

    /// Единственное место, где работа меняет этап.
    pub fn shift(&mut self, next: Stage, now: Duration) -> Result<(), WrongStep> {
        if !self.stage.may_become(&next) {
            return Err(WrongStep);
        }
        match next {
            Stage::Paused => {
                self.ran = self.ran_by(now);
                self.running_since = None;
            }
            Stage::Running { .. } | Stage::Publishing { .. } => {
                self.running_since = self.running_since.or(Some(now));
            }
            // Пока остановка не подтверждена, время идёт: место всё ещё занято.
            Stage::Stopping { .. } => self.signal.stop(),
            Stage::Queued => {}
        }
        let is_publishing = |stage: &Stage| matches!(stage, Stage::Publishing { .. });
        if is_publishing(&self.stage) != is_publishing(&next) {
            self.signal.turn_publishing();
        }
        if matches!(next, Stage::Running { .. }) {
            self.hear(now);
        }
        self.stage = next;
        // О новом этапе расскажут и так, а прежняя доля уже ни о чём не говорит.
        self.tell_at = None;
        Ok(())
    }

    /// Ещё не остановлена и не ставит готовое на место: её итог можно принять.
    pub fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Running { .. } | Stage::Paused)
    }

    pub fn is_ready(&self) -> bool {
        self.stage == Stage::Queued && self.waits_for.is_empty()
    }

    pub fn is_queued(&self) -> bool {
        self.stage == Stage::Queued
    }

    pub fn ran_by(&self, now: Duration) -> Duration {
        let this_time = self
            .running_since
            .map_or(Duration::ZERO, |since| now.saturating_sub(since));
        self.ran.saturating_add(this_time)
    }

    pub fn time_limit(&self) -> Option<Duration> {
        self.order.limits.run_ms.map(Duration::from_millis)
    }

    /// Когда выйдет время. `None` — предела нет, работа не идёт или уже останавливается.
    pub fn deadline(&self, now: Duration) -> Option<Duration> {
        let is_counted = matches!(self.stage, Stage::Running { .. });
        let left = self.time_limit()?.saturating_sub(self.ran_by(now));
        is_counted.then(|| now.saturating_add(left))
    }

    fn hear(&mut self, now: Duration) {
        self.heard = Heard {
            beats: self.signal.beats(),
            at: now,
            looked_at: now,
        };
    }

    /// Готовое не взяли: дальше ждут заказчика, сколько бы он ни думал.
    pub fn await_customer(&mut self) {
        self.awaits_customer = true;
    }

    /// Готовое несут снова, и перед этим ещё раз смотрят на диск: молчать опять нельзя.
    pub fn bring_again(&mut self, now: Duration) {
        self.awaits_customer = false;
        self.hear(now);
    }

    /// Сколько ей можно молчать прямо сейчас. `None` — сколько угодно: предела нет, она стоит или ждут не её.
    fn may_be_silent_for(&self) -> Option<Duration> {
        let limit = self.order.limits.silent_ms.map(Duration::from_millis);
        let is_working = matches!(self.stage, Stage::Running { .. }) && !self.awaits_customer;
        limit.filter(|_| is_working)
    }

    /// Прислушивается. Ответ есть, если исполнитель молчит дольше дозволенного: сколько ему позволяли.
    pub fn overdue_silence(&mut self, now: Duration) -> Option<Duration> {
        let limit = self.may_be_silent_for()?;
        if self.signal.beats() != self.heard.beats {
            self.hear(now);
            return None;
        }
        self.heard.looked_at = now;
        (now.saturating_sub(self.heard.at) >= limit).then_some(limit)
    }

    /// Когда прислушаться в следующий раз.
    pub fn listen_at(&self) -> Option<Duration> {
        let limit = self.may_be_silent_for()?;
        let soon = self.heard.looked_at + limit / LOOKS_PER_SILENCE;
        Some(soon.min(self.heard.at.saturating_add(limit)))
    }

    /// Готовое уже встаёт на место, и остановятся после. Первая причина остаётся. `false` — сейчас ничего не ставят.
    pub fn stop_after_publishing(&mut self, stopped: JobState) -> bool {
        let Stage::Publishing { then, .. } = &mut self.stage else {
            return false;
        };
        then.get_or_insert(stopped);
        self.signal.stop();
        true
    }

    /// Слово о доле, если его пора сказать.
    pub fn word_due(&mut self, now: Duration) -> Option<JobView> {
        self.tell_at.filter(|at| *at <= now)?;
        self.tell_at = None;
        self.told_at = now;
        Some(self.view(self.state(), now))
    }

    pub fn state(&self) -> JobState {
        match &self.stage {
            // Порядок зависит от того, какой исполнитель придёт первым, поэтому места в очереди не обещаем.
            Stage::Queued => JobState::Queued { ahead: None },
            Stage::Running { progress } => JobState::Running {
                progress: *progress,
            },
            Stage::Paused => JobState::Paused,
            Stage::Publishing {
                then: None,
                progress,
            } => JobState::Publishing {
                progress: *progress,
            },
            Stage::Publishing { then: Some(_), .. } | Stage::Stopping { .. } => JobState::Stopping,
        }
    }

    pub fn view(&self, state: JobState, now: Duration) -> JobView {
        let order = &self.order;
        let job = Job {
            id: self.id,
            kind: order.kind.clone(),
            owner: self.owner(),
            operation: order.operation.clone(),
            input: order.input,
            versions: order.inputs_told(),
            after: order.after.clone(),
            priority: order.priority,
            can_cancel: order.can_cancel,
            outlives_client: order.when_client_leaves == WhenClientLeaves::Finish,
            limits: order.limits,
            cost: JobCost {
                run_ms: u64::try_from(self.ran_by(now).as_millis()).unwrap_or(u64::MAX),
                memory_bytes: self.memory_bytes,
            },
            state,
        };
        JobView {
            job,
            order: self.order_number(),
            permit: self.permit.clone(),
        }
    }
}
