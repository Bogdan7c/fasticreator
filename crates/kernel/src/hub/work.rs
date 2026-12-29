//! Работы: заказ, исполнение, отмена, итог.
use super::Hub;
use crate::{
    clients::Link,
    events::{Cause, News},
    jobs::{Customer, Expected, Inputs, JobOrder, JobRun, Outcome, Report, Settled},
    record,
    rights::{Need, Permit},
    time::Now,
};
use protocol::{EventBody, InputVersions, Job, JobId, JobState, Refusal, RefusalCode};

impl Hub {
    /// Клиент заказывает работу. Она держится на праве `need`: отзовут его — остановится и она.
    pub fn order_job(
        &mut self,
        link: Link,
        need: &Need,
        order: JobOrder,
        now: Now,
    ) -> Result<JobId, Refusal> {
        let moment = self.advance(now);
        let customer = Customer {
            client: link.client,
            standing: self.clients.here(link)?.standing.clone(),
        };
        // Место и зависимости раньше права: иначе отказ «очередь полна» истратил бы разрешение «один раз».
        self.jobs
            .has_room(Some(&customer.standing), &self.limits.jobs)?;
        // Опереться можно только на то, что клиент видит: по другому ответу он узнал бы о чужой работе.
        for base in &order.after {
            self.job(link, *base, now)?;
        }
        let waits_for = self.jobs.unfinished(&order.after)?;
        let need = Need {
            operation: order.operation.clone(),
            ..need.clone()
        };
        let permit = self.authorize(link, &need, now)?;
        let id = self.jobs.add(
            order,
            Some(customer),
            Some(permit),
            waits_for,
            moment.running,
        );
        self.settle_up();
        Ok(id)
    }

    /// То же по разрешениям, которые клиент уже получил: действие началось раньше, чем выяснилось, что оно долгое. Работа
    /// держится на всех сразу.
    pub fn order_permitted_job(
        &mut self,
        link: Link,
        permits: Vec<Permit>,
        order: JobOrder,
        now: Now,
    ) -> Result<JobId, Refusal> {
        self.confirm_all(&permits, now)?;
        let customer = Customer {
            client: link.client,
            standing: self.clients.here(link)?.standing.clone(),
        };
        self.jobs
            .has_room(Some(&customer.standing), &self.limits.jobs)?;
        for base in &order.after {
            self.job(link, *base, now)?;
        }
        let waits_for = self.jobs.unfinished(&order.after)?;
        let permit = Permit::of_all(permits);
        let now = self.now.running;
        let id = self.jobs.add(order, Some(customer), permit, waits_for, now);
        self.settle_up();
        Ok(id)
    }

    /// Ядро заводит работу само.
    pub fn order_own_job(&mut self, order: JobOrder, now: Now) -> Result<JobId, Refusal> {
        let now = self.advance(now);
        self.jobs.has_room(None, &self.limits.jobs)?;
        let waits_for = self.jobs.unfinished(&order.after)?;
        let id = self.jobs.add(order, None, None, waits_for, now.running);
        self.settle_up();
        Ok(id)
    }

    /// Следующая работа для исполнителя, который умеет `kinds`. `None` — готовых нет:
    /// [`ear_for_executors`](Self::ear_for_executors) разбудит, когда появятся.
    pub fn start_next_job(&mut self, kinds: &[&str], now: Now) -> Option<JobRun> {
        let now = self.advance(now);
        self.jobs.check_on_executors(now.running);
        let run = self.jobs.start_next(kinds, &self.limits.jobs, now.running);
        self.settle_up();
        run
    }

    /// Начинает названную работу: для исполнителя, который порядок выбирает сам.
    pub fn start_job(&mut self, job: JobId, now: Now) -> Result<JobRun, Refusal> {
        let now = self.advance(now);
        let run = self.jobs.start(job, now.running);
        self.settle_up();
        run
    }

    /// Доля и занятая память. Вышла за предел — работе велено остановиться.
    pub fn report_job(&mut self, run: &JobRun, report: Report, now: Now) {
        let now = self.advance(now);
        self.jobs
            .report(run, report, &self.limits.jobs, now.running);
        self.settle_up();
    }

    /// Исполнитель уступил место показу. На паузе время работы не идёт.
    pub fn pause_job(&mut self, run: &JobRun, now: Now) -> Result<(), Refusal> {
        let now = self.advance(now);
        let paused = self.jobs.pause(run, now.running);
        self.settle_up();
        paused
    }

    pub fn resume_job(&mut self, run: &JobRun, now: Now) -> Result<(), Refusal> {
        let now = self.advance(now);
        let resumed = self.jobs.resume(run, now.running);
        self.settle_up();
        resumed
    }

    /// Исполнитель закончил: с результатом, с ошибкой или потому, что велели. `current` — нынешние версии
    /// входов: расхождение с заказанными означает, что результат уже не о том.
    ///
    /// Результат применяют к документу только при [`Settled::Accepted`] и под тем же замком.
    pub fn finish_job(
        &mut self,
        run: JobRun,
        outcome: Outcome,
        current: &InputVersions,
        now: Now,
    ) -> Settled {
        self.settle_job(run, outcome, Inputs::Now(current), now)
    }

    /// То же, когда документа, для которого считали, больше нет: результат уже ни о чём.
    pub(crate) fn finish_job_for_nothing(
        &mut self,
        run: JobRun,
        outcome: Outcome,
        now: Now,
    ) -> Settled {
        self.settle_job(run, outcome, Inputs::Gone, now)
    }

    fn settle_job(
        &mut self,
        run: JobRun,
        outcome: Outcome,
        current: Inputs<'_>,
        now: Now,
    ) -> Settled {
        let now = self.advance(now);
        let id = run.id();
        let had_result = matches!(outcome, Outcome::Done(_));
        let (clients, accounts) = (&self.clients, &self.accounts);
        let permitted = |permit: &Permit| match clients.get(permit.client) {
            Some(client) => {
                let rights = &accounts.of(&client.standing).rights;
                rights.honours(permit, now.unix_seconds)
            }
            // Заказчика отключили насовсем, и его работы уже остановлены.
            None => Err(Refusal::new(RefusalCode::Forbidden)),
        };
        let settled = self
            .jobs
            .finish(run, outcome, current, permitted, now.running);
        if had_result && settled != Settled::Accepted {
            record::result_dropped(id, settled);
        }
        self.settle_up();
        settled
    }

    /// Ждут ли ещё результата этой работы. `Err` — право, по которому её заказали, с тех пор отобрали.
    pub(crate) fn expected(&mut self, run: &JobRun, now: Now) -> Result<Option<Expected>, Refusal> {
        self.advance(now);
        self.settle_up();
        let Some(expected) = self.jobs.expected(run) else {
            return Ok(None);
        };
        if let Some(permit) = &expected.permit {
            let gone = || Refusal::new(RefusalCode::Forbidden);
            let customer = self.clients.get(permit.client).ok_or_else(gone)?;
            self.honours(customer, permit)?;
        }
        Ok(Some(expected))
    }

    /// Останавливает все работы этих видов: исполнять их больше некому.
    pub fn stop_jobs(&mut self, kinds: &[&str], now: Now) {
        let now = self.advance(now);
        self.jobs.stop_where(now.running, |job| {
            kinds.contains(&job.kind).then_some(JobState::Cancelled)
        });
        self.settle_up();
    }

    /// Отменяет свою работу, владелец — любую. Идущая работа остановится, когда это подтвердит исполнитель.
    pub fn cancel_job(&mut self, link: Link, job: JobId, now: Now) -> Result<(), Refusal> {
        let moment = self.advance(now);
        let seen = self.job(link, job, now)?;
        let is_owner = self.clients.here(link)?.is_owner();
        if !is_owner && seen.owner != Some(link.client) {
            return Err(Refusal::new(RefusalCode::Forbidden).with("job", job.0));
        }
        let cancelled = self.jobs.cancel(job, moment.running);
        self.settle_up();
        cancelled
    }

    /// Что с работой. `outcome_unknown` — она была, но её итог уже забыт; `not_found` — такой не было или она
    /// не для этих глаз.
    pub fn job(&mut self, link: Link, job: JobId, now: Now) -> Result<Job, Refusal> {
        let now = self.advance(now);
        let client = self.clients.here(link)?;
        let found = self.jobs.find(job, now.running)?;
        let rights = &self.accounts.of(&client.standing).rights;
        client
            .eyes(rights, now)
            .job(found)
            .ok_or_else(|| Refusal::new(RefusalCode::NotFound).with("job", job.0))
    }

    pub(super) fn announce_jobs(&mut self) {
        for told in self.jobs.take_changes() {
            let cause = Cause {
                client: told.job.owner,
                operation: told.job.operation.clone(),
            };
            let body = EventBody::Job {
                job: Box::new(told.job.clone()),
            };
            let event = self.tell(News::new(cause, body), told.permit);
            record::job_changed(&told.job, event);
        }
        self.jobs.forget_finished(self.limits.jobs.finished_kept);
    }
}
