//! Окно как заказчик служб: просит тем же действием, что и чужая программа, а дальше спрашивает, как дела.
//!
//! Двигает работу не окно, и даже просьбу составляют не в его потоке: [`Clerk`](crate::session::works::Clerk). Отказать в работе и не справиться
//! с ней для окна одно и то же: и то и другое — [`JobState::Failed`].
//!
//! О конце чужих работ окну рассказывает ядро, и рассказать может дважды или с опозданием. Поэтому столам достаётся только готовое и только из
//! открытого проекта ([`WindowController::take_done_works`]), а другой дороги к нему нет.
use super::{CutShort, WindowController};
use crate::{
    identity::SystemIdentities,
    model::{identity::IdentitySource as _, ids::ClipId, ids::MediaId},
    session::works::{Clerk, Pursuit, Ticket, Works},
    state::works::AwaitedWork,
    ui::notices,
};
use kernel::{ProjectTurn, reasons};
use operations::wire::ids::Numbered;
use protocol::{
    Action, ClientId, Job, JobId, JobState, OperationId, Refusal, RefusalCode, Request, RequestId,
    ServerMessage, Value, VariantId,
};
use serde::Serialize;

/// Готовое, которое чья-то служба сделала для открытого проекта или для любого.
#[derive(Debug)]
pub struct DoneWork {
    /// Какая служба.
    pub kind: String,
    /// Что она рассказала.
    pub told: Value,
    /// Ветка, для которой считали. `None` — до проекта ей дела не было.
    pub variant: Option<VariantId>,
}

#[cfg(test)]
thread_local! {
    /// Проверка ждёт: сразу после ближайшего «кончилась» окну приходит посторонняя новость.
    static NEWS_AFTER_AN_END: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Имя новой операции окна. Каждое новое: повторов у окна не бывает.
pub(super) fn new_operation() -> Result<OperationId, String> {
    let name = OperationId::new(format!("window:{}", SystemIdentities.fresh()));
    name.map_err(|error| format!("{error:?}"))
}

/// Просьба, вход которой станет известен по чужому итогу.
fn by_result<Input: Serialize>(
    asked: Action,
    next: impl FnOnce(&Value) -> Option<Input> + Send + 'static,
) -> impl FnOnce(&Value) -> Option<Action> + Send + 'static {
    move |told| {
        let input = serde_json::to_value(next(told)?);
        let input = input.inspect_err(|error| eprintln!("Вход {}: {error}", asked.action));
        Some(Action {
            input: input.ok()?,
            ..asked
        })
    }
}

impl WindowController {
    /// Просит службу взяться за дело. Просьба относится к проекту, который сейчас на экране: пока её составят, могут открыть другой, и тогда
    /// её не примут.
    pub fn order(&self, action: &str, input: &impl Serialize) -> Ticket {
        self.order_with(action, input, |clerk, action| clerk.ask(action))
    }

    /// То же, но начнут её не раньше, чем кончится `first`. Кадров окна для этого не нужно.
    pub fn order_after(&self, first: &Ticket, action: &str, input: &impl Serialize) -> Ticket {
        self.order_with(action, input, |clerk, action| {
            clerk.ask_after(first, action)
        })
    }

    /// Просит о деле, а не об одной работе: поменялся посреди неё монтаж — её сделают снова, уже о нынешнем. Кадров окна и для этого не нужно.
    pub fn pursue(&self, action: &str, input: &impl Serialize, pursuit: Pursuit) -> Ticket {
        self.order_with(action, input, |clerk, action| clerk.pursue(action, pursuit))
    }

    /// Просит вслед за `first`, по её итогу: `next` читает его. Ответил `None` — просить не о чем. Окно к тому мигу может быть и свёрнуто.
    pub fn order_with_result_of<Input: Serialize>(
        &self,
        first: &Ticket,
        action: &'static str,
        next: impl FnOnce(&Value) -> Option<Input> + Send + 'static,
    ) -> Ticket {
        self.order_with(action, &Value::Null, |clerk, asked| {
            clerk.ask_with_result_of(first, by_result(asked, next))
        })
    }

    /// То же, но о деле, а не об одной работе.
    pub fn pursue_with_result_of<Input: Serialize>(
        &self,
        first: &Ticket,
        action: &'static str,
        next: impl FnOnce(&Value) -> Option<Input> + Send + 'static,
        pursuit: Pursuit,
    ) -> Ticket {
        self.order_with(action, &Value::Null, |clerk, asked| {
            clerk.pursue_with_result_of(first, by_result(asked, next), pursuit)
        })
    }

    /// Зовёт `act`, когда эта работа кончится, даже если кадров у окна нет. Зовут не в потоке окна.
    pub fn when_over(&self, work: &Ticket, act: impl FnOnce(&JobState) + Send + 'static) {
        self.clerk.when_over(work, act);
    }

    fn order_with(
        &self,
        action: &str,
        input: &impl Serialize,
        ask: impl FnOnce(&Clerk, Action) -> Ticket,
    ) -> Ticket {
        let failed = |why: String| {
            eprintln!("Окно не заказало {action}: {why}");
            Ticket::refused(Refusal::new(RefusalCode::Failed))
        };
        let input = match serde_json::to_value(input) {
            Ok(input) => input,
            Err(error) => return failed(error.to_string()),
        };
        match new_operation() {
            Ok(operation) => {
                #[cfg(test)]
                let told = input.clone();
                let ticket = ask(
                    &self.clerk,
                    Action {
                        operation,
                        seen: Some(self.sight.event),
                        action: action.to_owned(),
                        input,
                    },
                );
                #[cfg(test)]
                crate::app::reached::note_work(action, &told, &ticket);
                self.wanted.add(action, &ticket);
                ticket
            }
            Err(why) => failed(why),
        }
    }

    /// Как дела у просьбы и у работы, которая из неё вышла.
    pub fn work_state(&self, work: &Ticket) -> JobState {
        let state = self.as_seen(work.state(&self.session, self.link));
        #[cfg(test)]
        if state.is_over() && NEWS_AFTER_AN_END.replace(false) {
            self.ear.waker().wake();
        }
        state
    }

    /// Чужие новости приходят когда угодно, и между двумя взглядами одного кадра тоже. Проверке нужен именно такой миг.
    #[cfg(test)]
    pub fn brings_news_after_the_next_end(&self) {
        NEWS_AFTER_AN_END.set(true);
    }

    /// Та новость ещё не приходила.
    #[cfg(test)]
    pub fn still_owes_that_news(&self) -> bool {
        NEWS_AFTER_AN_END.get()
    }

    /// Вышло ли у неё. Спрашивают само ядро: окну её итог может быть ещё не виден.
    pub fn has_done(&self, work: &Ticket) -> bool {
        matches!(work.state(&self.session, self.link), JobState::Done { .. })
    }

    /// Как дела у работы заказа с этим местом.
    pub fn look_at_nth_work(&self, work: &Ticket, at: usize) -> JobState {
        self.as_seen(work.look_at_nth(&self.session, self.link, at))
    }

    /// Готовой окно зовёт работу, только когда её итог уже мог увидеть. Работа кончается на потоке служб, и кончиться она может после того,
    /// как окно в этом кадре прочитало новости: тогда «готово» было бы сказано над прежним документом. Непрочитанная новость значит, что
    /// итог встанет на место со следующим чтением. Ядро меняет состояние работы и звонит окну под одним замком, поэтому проверять после
    /// чтения состояния довольно.
    fn as_seen(&self, state: JobState) -> JobState {
        match state {
            JobState::Done { .. } if self.ear.has_unheard() => {
                JobState::Publishing { progress: None }
            }
            state => state,
        }
    }

    /// Останавливает её одну, даже если просьба работами ещё не стала.
    pub fn stop_nth_work(&self, work: &Ticket, at: usize) {
        work.give_up_nth(&self.session, self.link, at);
    }

    /// Просьбы окна, которые ещё не кончились, в том порядке, в каком их сделали. `name_of` называет чужую программу.
    pub fn awaited_works(
        &self,
        works: &Works,
        name_of: impl Fn(ClientId) -> String,
    ) -> Vec<AwaitedWork> {
        let look = |ticket: &Ticket| ticket.look(&self.session, self.link);
        self.wanted
            .awaited(works, self.link.client(), look, name_of)
    }

    /// Просьбы окна, которые закрытие оборвало бы без следа.
    pub fn works_cut_short_by_closing(&self, works: &Works) -> Vec<CutShort> {
        let state_of = |ticket: &Ticket| ticket.state(&self.session, self.link);
        self.wanted.cut_short_by_closing(works, state_of)
    }

    /// Человек нажал Stop в общей полосе. Узнаёт об этом и тот стол, который работу заказал: она кончится отменой.
    pub fn stop_wanted(&self, number: u64) {
        if let Some(work) = self.wanted.find(number) {
            self.stop_work(&work);
        }
    }

    /// Останавливает работу. Кончилась сама — останавливать нечего.
    pub fn stop_work(&self, work: &Ticket) {
        #[cfg(test)]
        self.note_stop();
        work.give_up(&self.session, self.link);
    }

    /// То же для работы, которую заказало не окно или заказало давно: её знают по номеру. Кончилась раньше — останавливать нечего.
    pub fn cancel_job(&self, job: JobId) {
        #[cfg(test)]
        self.note_stop();
        let Err(refusal) = self.session.cancel_job(self.link, job) else {
            return;
        };
        if refusal.reason.as_deref() != Some(reasons::JOB_IS_OVER) {
            eprintln!("Работу не отменить: {:?}", refusal.reason);
        }
    }

    /// Почему работа кончилась ничем. Имён в отказе нет, только номера: у заказчика может не быть права на них. Окно же узнаёт предмет по
    /// номеру и называет его человеку.
    pub fn refusal_text(&self, refusal: &Refusal) -> String {
        notices::work_refusal_text(refusal, self.subject_of(refusal).as_deref())
    }

    /// Имя файла или клипа, о котором отказ.
    fn subject_of(&self, refusal: &Refusal) -> Option<String> {
        let document = self.stored_document();
        let media = numbered::<MediaId>(refusal, "media");
        if let Some(source) = media.and_then(|media| document.media_source(media)) {
            return Some(source.name().to_owned());
        }
        let clip = numbered::<ClipId>(refusal, "clip")?;
        let mut clips = document.clips_everywhere();
        Some(clips.find(|own| own.id() == clip)?.name().to_owned())
    }

    /// Который проект открыт: заказанное для прежнего к новому не относится.
    pub fn project_turn(&self) -> ProjectTurn {
        self.sight.project
    }

    /// Что готово с прошлого раза, кто бы это ни заказал. Итог прежнего проекта, отменённая работа и неудача сюда не попадают: менять по ним в
    /// окне нечего. Готовое мог уже отменить или сменить кто-то ещё, и стоит ли оно на месте, стол сверяет по версии из рассказа.
    pub fn take_done_works(&mut self) -> Vec<DoneWork> {
        let here = self.sight.project;
        let ended = std::mem::take(&mut self.ended_works).into_iter();
        let done = ended.filter_map(|job| {
            // Работе, которая считала для проекта, он назван всегда.
            let is_ours = job.input.is_none() || here.is_of(&job);
            match job.state {
                JobState::Done { result } if is_ours => Some(DoneWork {
                    kind: job.kind,
                    told: result.unwrap_or_default(),
                    variant: job.input.map(|input| input.variant),
                }),
                _ => None,
            }
        });
        done.collect()
    }

    /// Часть новостей потерялась: окно за ними не успевало. О каких работах они были, уже не узнать, поэтому концом считают все, которые ядро
    /// ещё помнит: узнать о конце второй раз безвредно, а не узнать вовсе — нет.
    pub(super) fn recall_ended_works(&mut self) {
        if let Some(jobs) = self.known_jobs() {
            self.wanted.hear_all(&jobs);
            let ended = jobs.into_iter();
            self.ended_works = ended.filter(|job| job.state.is_over()).collect();
        }
    }

    /// Работы, которые ядро ещё помнит, чьи бы они ни были.
    fn known_jobs(&self) -> Option<Vec<Job>> {
        let asked = Request::Situation;
        match self.session.handle(self.link, RequestId(0), asked) {
            ServerMessage::Situation { situation, .. } => Some(situation.jobs),
            other => {
                eprintln!("Работы не перечитались: {other:?}");
                None
            }
        }
    }

    /// Что ещё не кончилось: и то, о чём просило окно, и то, за что службы взялись сами.
    #[cfg(test)]
    pub fn unfinished_works(&self) -> Vec<String> {
        let (tickets, _) = self.wanted.known();
        // Новостей свёрнутое окно не читает, поэтому спрашивают само ядро, а не то, что окно уже увидело.
        let asked = tickets
            .iter()
            .map(|own| own.state(&self.session, self.link));
        let asked = asked.filter(|state| !state.is_over());
        let asked = asked.map(|state| format!("просьба: {state:?}"));
        let jobs = self.known_jobs().unwrap_or_default().into_iter();
        let jobs = jobs.filter(|job| !job.state.is_over());
        let jobs = jobs.map(|job| format!("{}: {:?}", job.kind, job.state));
        asked.chain(jobs).collect()
    }

    /// Просьбы окна стоят, пока их не отпустят.
    #[cfg(test)]
    pub fn holds_works(&self, is_held: bool) {
        self.clerk.holds(is_held);
    }

    /// О чём окно просило после стольких просьб.
    #[cfg(test)]
    pub fn asked_after(&self, times: u64) -> Vec<String> {
        self.wanted.asked_after(times)
    }

    /// Окно попросило что-то остановить, помимо [`Self::stop_work`] и [`Self::cancel_job`].
    #[cfg(test)]
    pub fn note_stop(&self) {
        self.stops.set(self.stops.get() + 1);
    }

    /// Сколько раз окно просило что-нибудь остановить.
    #[cfg(test)]
    pub fn stops_asked(&self) -> u64 {
        self.stops.get()
    }

    /// Сколько раз окно о чём-нибудь просило.
    #[cfg(test)]
    pub fn asked_times(&self) -> u64 {
        self.wanted.known().1
    }
}

/// Номер предмета этого вида, если отказ его назвал.
fn numbered<Id: Numbered>(refusal: &Refusal, detail: &str) -> Option<Id> {
    let name = refusal.details.get(detail).and_then(Value::as_str)?;
    Id::of_name(&name.parse().ok()?)
}
