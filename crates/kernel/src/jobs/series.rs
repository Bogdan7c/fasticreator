//! Заказ из нескольких работ. В очереди он занимает одно место, помнят его итоги, пока он не кончится весь, и отзывают его целиком.
use super::{
    Customer, JobSeries, Jobs,
    entry::{Entry, Stage},
    run::StopFlag,
};
use crate::{limits::QueueLimits, rights::Permit};
use protocol::{ClientId, JobId, JobState, Refusal};
use std::{collections::BTreeSet, sync::Arc, time::Duration};

/// Который это заказ: номер первой его работы. У одиночной работы — её собственный.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct OrderNumber(pub JobId);

/// Что работа знает о заказе, в котором она не одна.
pub(super) struct Membership {
    pub number: OrderNumber,
    /// Знак, по которому заказ отзывают целиком. У самих работ знаки свои: остановить можно и одну.
    pub sign: StopFlag,
}

/// Заказ целиком: сколько работ уже кончилось и чем заняты остальные.
#[derive(Clone, Debug, PartialEq)]
pub struct SeriesLook {
    pub over: usize,
    pub all: usize,
    /// Состояние всех вместе. Кончились все — `done`, чем бы ни кончилась каждая: итог у каждой свой.
    pub state: JobState,
}

impl Jobs {
    /// Возьмут ли заказ. Место в очереди ему нужно одно, сколько бы работ в нём ни было.
    pub fn admits_series(
        &self,
        series: &JobSeries,
        of: &Customer,
        limits: &QueueLimits,
    ) -> Result<(), Refusal> {
        series.check(limits.jobs_in_series)?;
        for own in &series.jobs {
            self.serves(&own.order.kind)?;
        }
        self.has_room(Some(&of.standing), limits)
    }

    /// Заводит все работы заказа. Номера идут подряд, в том же порядке. `waits_for` — чего каждой ждать помимо соседей: мест столько же, сколько работ.
    pub fn add_series(
        &mut self,
        (series, sign): (JobSeries, StopFlag),
        customer: &Customer,
        permit: Option<&Permit>,
        waits_for: Vec<BTreeSet<JobId>>,
        now: Duration,
    ) -> Vec<JobId> {
        let first = self.last + 1;
        let place = |at: usize| JobId(first + at as u64);
        let count = series.jobs.len();
        for (own, mut waits_for) in series.jobs.into_iter().zip(waits_for) {
            let mut order = own.order;
            let neighbours = own.after.into_iter().map(place);
            // Соседей называют и клиенту: по ним видно, почему работа стоит.
            order.after.extend(neighbours.clone());
            waits_for.extend(neighbours);
            let stop = StopFlag::default();
            if sign.is_raised() {
                stop.raise();
            }
            let customer = Some(customer.clone());
            let mut entry = Entry::new(
                self.next_number(),
                (order, stop.0),
                customer,
                permit.cloned(),
                waits_for,
            );
            entry.series = Some(Membership {
                number: OrderNumber(JobId(first)),
                sign: sign.clone(),
            });
            self.enter(entry, now);
        }
        (0..count).map(place).collect()
    }

    /// Незаконченные работы, которые вышли из просьбы с этим знаком, от последней к первой: сначала останавливают тех, кто ждёт, иначе они кончились бы не
    /// отменой, а неудачей соседа.
    pub fn signed(&self, stop: &StopFlag) -> Vec<JobId> {
        let is_own = |job: &&Entry| {
            let series = job.series.as_ref();
            Arc::ptr_eq(&job.signal, &stop.0)
                || series.is_some_and(|series| Arc::ptr_eq(&series.sign.0, &stop.0))
        };
        let active = self.active.values().rev();
        active.filter(is_own).map(|job| job.id).collect()
    }

    /// Как дела у заказа этого клиента. Работы его идут подряд, начиная с `first`.
    pub fn look_at_series(&self, client: ClientId, first: JobId, all: usize) -> SeriesLook {
        let end = JobId(first.0.saturating_add(all as u64));
        let going = self.active.range(first..end).map(|(_, job)| job);
        let going: Vec<&Entry> = going.filter(|job| job.owner() == Some(client)).collect();
        let over = all.saturating_sub(going.len());
        let share_of = |job: &&Entry| match &job.stage {
            Stage::Running { progress } | Stage::Publishing { progress, .. } => {
                progress.unwrap_or(0.0)
            }
            _ => 0.0,
        };
        let done = over as f32 + going.iter().map(share_of).sum::<f32>();
        let progress = Some(done / all.max(1) as f32);
        let is_any = |suits: fn(&JobState) -> bool| going.iter().any(|job| suits(&job.state()));
        let state = if going.is_empty() {
            JobState::Done { result: None }
        } else if is_any(|state| {
            matches!(
                state,
                JobState::Running { .. } | JobState::Publishing { .. }
            )
        }) {
            JobState::Running { progress }
        } else if is_any(|state| *state == JobState::Paused) {
            JobState::Paused
        } else if is_any(|state| *state == JobState::Stopping) {
            JobState::Stopping
        } else if over > 0 {
            // Одна кончилась, а следующую ещё не взяли: заказ всё равно идёт.
            JobState::Running { progress }
        } else {
            JobState::Queued { ahead: None }
        };
        SeriesLook { over, all, state }
    }

    /// Забывает кончившееся: самые старые заказы, и каждый целиком. Пока у заказа есть незаконченные работы, итоги остальных нужны тому, кто их ждёт.
    pub fn forget_finished(&mut self, most: usize) {
        let extra = self.finished_orders.len().saturating_sub(most);
        if extra == 0 {
            return;
        }
        let going = self.active.values().filter_map(|job| job.series.as_ref());
        let going: BTreeSet<OrderNumber> = going.map(|series| series.number).collect();
        let mut forgotten = BTreeSet::new();
        for order in self.finished.iter().map(|told| told.order) {
            if forgotten.len() == extra {
                break;
            }
            if !going.contains(&order) {
                forgotten.insert(order);
            }
        }
        // Одним проходом: кончиться разом могли и тысячи.
        self.finished
            .retain(|told| !forgotten.contains(&told.order));
        self.finished_orders
            .retain(|order| !forgotten.contains(order));
    }
}
