//! Работы: заказ, исполнение, отмена, итог.
use super::Hub;
use crate::{
    clients::{Client, Link},
    events::{Cause, News},
    jobs::{
        Customer, Expected, Inputs, JobOrder, JobRun, JobSeries, NotPublished, Outcome, Overdue,
        OwnJob, Report, SeriesLook, Settled, StopFlag, Unawaited,
    },
    reasons, record,
    rights::{Need, Permit, Warrant, forbidden},
    session::Requester,
    time::Now,
};
use protocol::{ClientId, ConnectorId, EventBody, InputVersions, Job, JobId, Refusal, RefusalCode};
use std::path::PathBuf;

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
            .admits(&order, Some(&customer.standing), &self.limits.jobs)?;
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
            (order, StopFlag::default()),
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
        (order, stop): (JobOrder, StopFlag),
        now: Now,
    ) -> Result<JobId, Refusal> {
        self.confirm_all(&permits, now)?;
        let customer = Customer {
            client: link.client,
            standing: self.clients.here(link)?.standing.clone(),
        };
        self.jobs
            .admits(&order, Some(&customer.standing), &self.limits.jobs)?;
        for base in &order.after {
            self.job(link, *base, now)?;
        }
        let waits_for = self.jobs.unfinished(&order.after)?;
        let permit = Permit::of_all(permits);
        let now = self.now.running;
        let ordered = (order, stop);
        let id = self
            .jobs
            .add(ordered, Some(customer), permit, waits_for, now);
        self.settle_up();
        Ok(id)
    }

    /// То же для заказа из нескольких работ. Всё, из-за чего могут отказать, решают раньше, чем заведут первую.
    pub fn order_permitted_series(
        &mut self,
        link: Link,
        permits: Vec<Permit>,
        (series, stop): (JobSeries, StopFlag),
        now: Now,
    ) -> Result<Vec<JobId>, Refusal> {
        self.confirm_all(&permits, now)?;
        let customer = Customer {
            client: link.client,
            standing: self.clients.here(link)?.standing.clone(),
        };
        self.jobs
            .admits_series(&series, &customer, &self.limits.jobs)?;
        let mut waits_for = Vec::new();
        for own in &series.jobs {
            for base in &own.order.after {
                self.job(link, *base, now)?;
            }
            waits_for.push(self.jobs.unfinished(&own.order.after)?);
        }
        let permit = Permit::of_all(permits);
        let now = self.now.running;
        let ordered = (series, stop);
        let jobs = self
            .jobs
            .add_series(ordered, &customer, permit.as_ref(), waits_for, now);
        self.settle_up();
        Ok(jobs)
    }

    /// Как дела у заказа из нескольких работ, номера которых идут подряд.
    pub fn look_at_series(
        &mut self,
        link: Link,
        first: JobId,
        all: usize,
    ) -> Result<SeriesLook, Refusal> {
        self.clients.here(link)?;
        Ok(self.jobs.look_at_series(link.client, first, all))
    }

    /// Ядро заводит работу само.
    pub fn order_own_job(&mut self, order: JobOrder, now: Now) -> Result<JobId, Refusal> {
        self.order_ahead(order, now).map(|own| own.id())
    }

    /// То же для того, кто готовит впрок: чем работа кончилась, он узнаёт от неё самой. Не взяли из-за полной очереди — позвонят, когда в ней освободится место.
    pub(crate) fn order_ahead(&mut self, order: JobOrder, now: Now) -> Result<OwnJob, Refusal> {
        let now = self.advance(now);
        self.queue_ahead(order, None, now)
    }

    /// Служба продолжает по прежней просьбе клиента: работа идёт на его праве и кончается вместе с ним.
    pub(crate) fn order_ahead_for(
        &mut self,
        order: JobOrder,
        warrant: &Warrant,
        now: Now,
    ) -> Result<OwnJob, Refusal> {
        let now = self.advance(now);
        if warrant.is_void() {
            return Err(forbidden(&warrant.permit().need, reasons::EXPIRED));
        }
        self.confirm(warrant.permit(), now)?;
        self.queue_ahead(order, Some(warrant.permit().clone()), now)
    }

    fn queue_ahead(
        &mut self,
        order: JobOrder,
        permit: Option<Permit>,
        now: Now,
    ) -> Result<OwnJob, Refusal> {
        let admitted = self.jobs.admits(&order, None, &self.limits.jobs);
        self.owes_followers_a_ring |= admitted.is_err();
        admitted?;
        let waits_for = self.jobs.unfinished(&order.after)?;
        let stop = StopFlag::default();
        let ordered = (order, stop.clone());
        let id = self.jobs.add(ordered, None, permit, waits_for, now.running);
        self.settle_up();
        Ok(OwnJob::of(id, &stop))
    }

    /// Разрешение, на котором идёт эта работа: его берёт тот, кто после неё продолжит дело сам. `None` — права под ней уже нет или она их не требовала.
    pub(crate) fn warrant_of(&mut self, run: &JobRun, now: Now) -> Option<Warrant> {
        let now = self.advance(now);
        let permit = self.jobs.permit_of(run)?;
        self.warrant_on(permit, now).ok()
    }

    /// Разрешение дела на проверенном праве. Дальше ядро помнит его и пометит, когда право отберут или выйдет срок.
    pub(crate) fn warrant_on(&mut self, permit: Permit, now: Now) -> Result<Warrant, Refusal> {
        self.confirm(&permit, now)?;
        let warrant = Warrant::new(permit);
        let closed = || Refusal::new(RefusalCode::Forbidden).because(reasons::CONNECTION_CLOSED);
        let client = self.clients.get_mut(warrant.client()).ok_or_else(closed)?;
        client.warrants.retain(Warrant::is_held);
        client.warrants.push(warrant.clone());
        Ok(warrant)
    }

    /// Разрешения на те из этих прав, что открыты прямо сейчас: проба жеста уже опирается на них, называя такой-то файл. Отозвали
    /// — помечены навсегда, и вернувшееся до подтверждения право пробу не оживляет. О чём ещё надо спрашивать, спросят, когда
    /// жест подтвердят.
    pub(crate) fn warrants_for_open(
        &mut self,
        link: Link,
        needs: &[Need],
        now: Now,
    ) -> Result<Vec<Warrant>, Refusal> {
        let mut used = Vec::new();
        for need in needs {
            if let Some(permit) = self.open_permit(link, need, now)? {
                used.push(self.warrant_on(permit, now)?);
            }
        }
        Ok(used)
    }

    /// Чем кончилось разрешение дела. `None` — оно в силе.
    pub(crate) fn lapse_of(&mut self, warrant: &Warrant, now: Now) -> Option<Refusal> {
        let now = self.advance(now);
        if !warrant.is_void() {
            return None;
        }
        // Право могли уже вернуть: прежнему делу оно не достаётся, а причина тогда общая.
        let returned = || Refusal::new(RefusalCode::Forbidden).because(reasons::NOT_GRANTED);
        Some(
            self.confirm(warrant.permit(), now)
                .err()
                .unwrap_or_else(returned),
        )
    }

    pub(crate) fn connector_of(&self, client: ClientId) -> Option<ConnectorId> {
        self.clients.get(client)?.connector().cloned()
    }

    /// Кто заказал эту работу. `None` — служба взялась сама.
    pub(crate) fn customer_of(&mut self, run: &JobRun) -> Option<(ClientId, Requester)> {
        self.jobs.customer_of(run)
    }

    /// Работа перешла из очереди в руки, и там освободилось место.
    fn note_free_place(&mut self) {
        if std::mem::take(&mut self.owes_followers_a_ring) {
            self.ring_for_followers();
        }
    }

    /// Своя работа ядру больше не нужна. Клиентскую здесь не трогают.
    pub(crate) fn recall_own_job(&mut self, job: JobId, now: Now) {
        let now = self.advance(now);
        let own = self.jobs.find(job, now.running);
        if own.is_ok_and(|own| own.job.owner.is_none() && !own.job.state.is_over()) {
            // Отмену запрещают только клиентам.
            self.jobs.recall(job, now.running);
        }
        self.settle_up();
    }

    /// Следующая работа для исполнителя, который умеет `kinds`. `None` — готовых нет:
    /// [`ear_for_executors`](Self::ear_for_executors) разбудит, когда появятся.
    /// Незаконченные работы этих видов, чьи бы они ни были. Спрашивает их исполнитель, и прав здесь не сверяют: что из этого показать клиенту,
    /// решает он сам.
    pub(crate) fn unfinished_jobs(&mut self, kinds: &[&str], now: Now) -> Vec<Job> {
        let now = self.advance(now);
        self.jobs.unfinished_of(kinds, now.running).collect()
    }

    pub fn start_next_job(&mut self, kinds: &[&str], now: Now) -> Option<JobRun> {
        let now = self.advance(now);
        self.jobs.check_on_executors(now.running);
        let run = self.jobs.start_next(kinds, &self.limits.jobs, now.running);
        if run.is_some() {
            self.note_free_place();
        }
        self.settle_up();
        run
    }

    /// Начинает названную работу: для исполнителя, который порядок выбирает сам.
    pub fn start_job(&mut self, job: JobId, now: Now) -> Result<JobRun, Refusal> {
        let now = self.advance(now);
        let run = self.jobs.start(job, now.running);
        if run.is_ok() {
            self.note_free_place();
        }
        self.settle_up();
        run
    }

    /// Не велено ли этой работе остановиться к нынешнему мигу: сроки прав сперва доводят до него.
    pub(crate) fn is_still_wanted(&mut self, run: &JobRun, now: Now) -> bool {
        self.advance(now);
        self.settle_up();
        !run.should_stop()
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
        // Проект сверяет сессия: здесь о нём не знают.
        let current = Inputs::Now {
            versions: current,
            project: run.project(),
        };
        self.settle_job(run, outcome, current, now)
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

    pub(crate) fn settle_job(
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
                let rights = accounts.effective(client);
                rights.holds(permit, &client.questions, now)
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

    /// Этот файл работа сделала сама: [`Host::own_file`](crate::Host::own_file).
    pub(crate) fn add_own_file(&mut self, run: &JobRun, file: PathBuf) {
        self.jobs.add_own_file(run, file);
    }

    /// Готовое этой работы пора ставить на место: [`Jobs::begin_publishing`](crate::jobs::Jobs::begin_publishing).
    pub(crate) fn begin_publishing(
        &mut self,
        run: &JobRun,
        current: Inputs<'_>,
        now: Now,
    ) -> Result<(), NotPublished> {
        let now = self.advance(now);
        // Право могло кончиться и само, по сроку: такую работу останавливают здесь.
        self.settle_up();
        let begun = self.jobs.begin_publishing(run, current, now.running);
        self.settle_up();
        begun
    }

    pub(crate) fn begin_next_file(&mut self, run: &JobRun, now: Now) -> Result<(), NotPublished> {
        // Срок мог выйти между файлами: тогда работу останавливают раньше, чем ставят следующий.
        self.advance(now);
        self.settle_up();
        self.jobs.begin_next_file(run)
    }

    pub(crate) fn end_publishing(&mut self, run: &JobRun, now: Now) {
        let now = self.advance(now);
        self.jobs.end_publishing(run, now.running);
        self.settle_up();
    }

    /// Готовое этой работы пока не взять: ждут её заказчика.
    pub(crate) fn await_customer(&mut self, run: &JobRun) {
        self.jobs.await_customer(run);
    }

    pub(crate) fn bring_job_again(&mut self, run: &JobRun, now: Now) {
        let now = self.advance(now);
        self.jobs.bring_again(run, now.running);
    }

    /// Нынешнее подключение клиента: права спрашивают у него.
    pub(crate) fn link_of(&self, client: ClientId) -> Result<Link, Refusal> {
        let link = self.clients.get(client).map(Client::link);
        link.ok_or_else(|| Refusal::new(RefusalCode::Forbidden).because(reasons::CONNECTION_CLOSED))
    }

    /// Кончилась ли она: с итогом, без него или давно забыта.
    pub(crate) fn is_job_over(&self, job: JobId) -> bool {
        !self.jobs.is_active(job)
    }

    /// Работа держится теперь и на этих правах: отзовут любое — остановится и она.
    pub(crate) fn add_permits(&mut self, run: &JobRun, permits: Vec<Permit>) {
        self.jobs.add_permits(run, permits);
    }

    /// Заказчик передумал. Работы с этим знаком уже есть — их отменяют, как любую; ещё нет — они такими и родятся. Третьего не бывает:
    /// регистрируют их под этим же замком.
    pub(crate) fn recall_order(
        &mut self,
        link: Link,
        stop: &StopFlag,
        now: Now,
    ) -> Result<(), Refusal> {
        let jobs = self.jobs.signed(stop);
        if jobs.is_empty() {
            stop.raise();
        }
        jobs.into_iter()
            .try_for_each(|job| self.cancel_job(link, job, now))
    }

    /// Делать работы этих видов сейчас некому: стоящие в очереди кончаются этим отказом, и новым отвечают им же.
    pub(crate) fn turn_away_jobs(&mut self, kinds: &[&str], why: &Refusal, now: Now) {
        let now = self.advance(now);
        self.jobs.turn_away(kinds, why, now.running);
        self.settle_up();
    }

    /// Исполнители этих видов вернулись.
    pub(crate) fn take_jobs_again(&mut self, kinds: &[&str]) {
        self.jobs.take_again(kinds);
        self.ring_for_followers();
    }

    /// Ждут ли ещё результата этой работы. Отобрали право, по которому её заказали, или вышел его срок — уже нет: такую останавливают
    /// вместе с правом.
    pub(crate) fn expected(&mut self, run: &JobRun, now: Now) -> Option<Expected> {
        self.advance(now);
        self.settle_up();
        self.jobs.expected(run)
    }

    /// Сколько работ возьмут из одной просьбы.
    pub(crate) const fn jobs_in_series(&self) -> usize {
        self.limits.jobs.jobs_in_series
    }

    /// Исполнять работы этих видов больше некому: начатым велено остановиться, стоящие в очереди кончились, а новых не берут.
    pub fn close_jobs(&mut self, kinds: &[&str], now: Now) {
        let now = self.advance(now);
        self.jobs.close(kinds, now.running);
        self.settle_up();
    }

    /// Исполнитель, которому велено остановиться, не отвечает: работу заканчивают без него.
    pub fn stop_waiting_for_job(&mut self, job: JobId, overdue: Overdue, now: Now) -> Unawaited {
        let now = self.advance(now);
        let ended = self.jobs.stop_waiting_for(job, overdue, now.running);
        self.settle_up();
        ended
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
        let rights = self.accounts.effective(client);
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
