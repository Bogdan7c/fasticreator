//! Просьбы окна к службам. Составляют их в стороне от него.
//!
//! Решают в миг просьбы только мгновенное: чья она и для какой версии документа. Дальше служба разбирает вход и называет, от чего зависит итог, а
//! на большом монтаже это заметная доля секунды. Поэтому окно получает [`Ticket`] сразу и дальше только спрашивает, как дела: отказ приходит той же
//! дорогой, что и неудача самой работы. Прямой дороги к действиям у окна нет, за этим следит правило `service` проверки архитектуры.
//!
//! Знак остановки заводит билет, и работа рождается уже с ним. Поэтому передумать можно в любой миг: ещё не принятая просьба станет работой,
//! которую никто не начнёт.
use kernel::{Link, Placing, Session, StopFlag, Waker, reasons};
use protocol::{Action, JobId, JobState, Refusal, RefusalCode};
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicUsize, Ordering},
};

/// Столько просьб разом составляют для одного окна. Не настройка: обычно их одна-две, а каждая держит поток.
const AT_ONCE: usize = 16;

/// Просьба окна: ещё составляется, принята или отклонена. Копия — о той же просьбе.
#[derive(Clone, Debug)]
pub struct Ticket(Arc<Own>);

#[derive(Debug)]
struct Own {
    stop: StopFlag,
    fate: Mutex<Fate>,
}

#[derive(Debug)]
enum Fate {
    Underway,
    Taken(JobId),
    Refused(Refusal),
}

impl Ticket {
    fn of(stop: StopFlag, fate: Fate) -> Self {
        let fate = Mutex::new(fate);
        Self(Arc::new(Own { stop, fate }))
    }

    /// Просьба, которую и составить не вышло.
    pub fn refused(refusal: Refusal) -> Self {
        Self::of(StopFlag::default(), Fate::Refused(refusal))
    }

    fn fate(&self) -> MutexGuard<'_, Fate> {
        self.0.fate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Номер работы. `None` — его ещё или уже нет. Самому окну он ни к чему: работу оно знает по своей просьбе.
    #[cfg(test)]
    pub fn job(&self) -> Option<JobId> {
        match *self.fate() {
            Fate::Taken(job) => Some(job),
            _ => None,
        }
    }

    /// Как дела. Работу, чей итог ядро уже забыло, готовой или отменённой не зовут: чем она кончилась, неизвестно.
    pub fn state(&self, session: &Session, link: Link) -> JobState {
        let job = match &*self.fate() {
            Fate::Underway if self.0.stop.is_raised() => return JobState::Cancelled,
            Fate::Underway => return JobState::Queued { ahead: None },
            Fate::Refused(refusal) => {
                let refusal = refusal.clone();
                return JobState::Failed { refusal };
            }
            Fate::Taken(job) => *job,
        };
        match session.job(link, job) {
            Ok(job) => job.state,
            Err(refusal) => JobState::Failed { refusal },
        }
    }

    /// Больше не нужно, и неважно, успела ли из просьбы выйти работа. Кончилась сама — останавливать нечего.
    pub fn give_up(&self, session: &Session, link: Link) {
        if let Err(refusal) = session.recall_order(link, &self.0.stop) {
            eprintln!("Работу не остановить: {:?}", refusal.reason);
        }
    }
}

/// Составляет просьбы одного клиента. Каждую — в своём потоке: та, что зависла на диске, соседних не держит.
#[derive(Clone)]
pub struct Clerk {
    session: Session,
    link: Link,
    /// Окну пора взглянуть: просьба решилась. О самой работе расскажет ядро, а об отказе — только так.
    told: Waker,
    busy: Arc<AtomicUsize>,
}

/// Освобождает место, чем бы просьба ни кончилась.
struct Seat(Arc<AtomicUsize>);

impl Drop for Seat {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Clerk {
    pub fn new(session: Session, link: Link, told: Waker) -> Self {
        Self {
            session,
            link,
            told,
            busy: Arc::default(),
        }
    }

    /// Просит и не ждёт. Просьба — о том, что в документе сейчас, а составится раньше та, что проще.
    pub fn ask(&self, action: Action) -> Ticket {
        let seat = Seat(Arc::clone(&self.busy));
        if self.busy.fetch_add(1, Ordering::AcqRel) >= AT_ONCE {
            let busy = Refusal::new(RefusalCode::Busy).because(reasons::TOO_MANY_ORDERS);
            return Ticket::refused(busy);
        }
        let stop = StopFlag::default();
        let placing = match self.session.begin_order(self.link, action, stop.clone()) {
            Ok(placing) => placing,
            Err(refusal) => return Ticket::refused(refusal),
        };
        let ticket = Ticket::of(stop, Fate::Underway);
        let (placed, told) = (ticket.clone(), self.told.clone());
        let thread = std::thread::Builder::new().name("works-order".to_owned());
        let thread = thread.spawn(move || {
            let answer = Placing::place(placing);
            *placed.fate() = answer.map_or_else(Fate::Refused, Fate::Taken);
            drop(seat);
            told.wake();
        });
        if let Err(error) = thread {
            eprintln!("Просьбу некому составить: {error}");
            return Ticket::refused(Refusal::new(RefusalCode::Failed));
        }
        ticket
    }
}
