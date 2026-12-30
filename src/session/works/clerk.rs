//! Просьбы окна к службам. Составляют их в стороне от него.
//!
//! По дороге к номеру работы ядро раскрывает путь, снимает документ и входы. Пропавший сетевой диск держит это сколько угодно, а большой монтаж —
//! заметную долю секунды. Поэтому окно получает [`Ticket`] сразу и дальше только спрашивает, как дела: отказ приходит той же дорогой, что и
//! неудача самой работы. Прямой дороги к действиям у окна нет, за этим следит правило `service` проверки архитектуры.
use kernel::{Link, Session, Waker, reasons};
use protocol::{
    Action, JobId, JobState, Refusal, RefusalCode, Request, RequestId, ServerMessage, Value,
};
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicUsize, Ordering},
};

/// Столько просьб разом составляют для одного окна. Не настройка: обычно их одна-две, а больше их копится, только когда диск не отвечает, и
/// каждая держит поток.
const AT_ONCE: usize = 16;

/// Просьба окна: ещё составляется, принята или отклонена. Копия — о той же просьбе.
#[derive(Clone, Debug)]
pub struct Ticket(Arc<Mutex<Fate>>);

#[derive(Debug)]
enum Fate {
    Underway,
    /// Передумали раньше, чем просьбу приняли.
    Dropped,
    Taken(JobId),
    Refused(Refusal),
}

impl Ticket {
    fn of(fate: Fate) -> Self {
        Self(Arc::new(Mutex::new(fate)))
    }

    /// Просьба, которую и составить не вышло.
    pub fn refused(refusal: Refusal) -> Self {
        Self::of(Fate::Refused(refusal))
    }

    fn fate(&self) -> MutexGuard<'_, Fate> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Номер работы. `None` — его ещё или уже нет. Самому окну он ни к чему: работу оно знает по своей просьбе.
    #[cfg(test)]
    pub fn job(&self) -> Option<JobId> {
        match *self.fate() {
            Fate::Taken(job) => Some(job),
            _ => None,
        }
    }

    /// Как дела. Работу, которую ядро уже забыло, зовут отменённой: сказать о ней нечего.
    pub fn state(&self, session: &Session, link: Link) -> JobState {
        let job = match &*self.fate() {
            Fate::Underway => return JobState::Queued { ahead: None },
            Fate::Dropped => return JobState::Cancelled,
            Fate::Refused(refusal) => {
                let refusal = refusal.clone();
                return JobState::Failed { refusal };
            }
            Fate::Taken(job) => *job,
        };
        let known = session.job(link, job);
        known.map_or(JobState::Cancelled, |job| job.state)
    }

    /// Больше не нужно. Ту, что ещё составляют, отменят, как только ядро её примет.
    pub fn give_up(&self, session: &Session, link: Link) {
        let job = {
            let mut fate = self.fate();
            match *fate {
                Fate::Underway => {
                    *fate = Fate::Dropped;
                    return;
                }
                Fate::Dropped | Fate::Refused(_) => return,
                Fate::Taken(job) => job,
            }
        };
        cancel(session, link, job);
    }

    fn settle(&self, session: &Session, link: Link, answer: Result<JobId, Refusal>) {
        let late = {
            let mut fate = self.fate();
            match (&*fate, answer) {
                (Fate::Dropped, Ok(job)) => Some(job),
                (Fate::Dropped, Err(_)) => None,
                (_, Ok(job)) => {
                    *fate = Fate::Taken(job);
                    None
                }
                (_, Err(refusal)) => {
                    *fate = Fate::Refused(refusal);
                    None
                }
            }
        };
        if let Some(job) = late {
            cancel(session, link, job);
        }
    }
}

/// Кончилась сама — останавливать нечего.
fn cancel(session: &Session, link: Link, job: JobId) {
    if let Err(refusal) = session.cancel_job(link, job) {
        eprintln!("Работу не остановить: {:?}", refusal.reason);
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

    /// Просит и не ждёт. Порядка между просьбами нет: чья раньше составится, та раньше и встанет в очередь.
    pub fn ask(&self, action: Action) -> Ticket {
        let seat = Seat(Arc::clone(&self.busy));
        if self.busy.fetch_add(1, Ordering::AcqRel) >= AT_ONCE {
            let busy = Refusal::new(RefusalCode::Busy).because(reasons::EXECUTORS_STUCK);
            return Ticket::refused(busy);
        }
        let ticket = Ticket::of(Fate::Underway);
        let (own, placed) = (self.clone(), ticket.clone());
        let thread = std::thread::Builder::new().name("works-order".to_owned());
        let thread = thread.spawn(move || {
            let answer = own.order(action);
            placed.settle(&own.session, own.link, answer);
            drop(seat);
            own.told.wake();
        });
        if let Err(error) = thread {
            eprintln!("Просьбу некому составить: {error}");
            return Ticket::refused(Refusal::new(RefusalCode::Failed));
        }
        ticket
    }

    fn order(&self, action: Action) -> Result<JobId, Refusal> {
        let request = Request::Act(action);
        match self.session.handle(self.link, RequestId(0), request) {
            ServerMessage::Done { output, .. } => {
                let job = output.get("job").and_then(Value::as_u64);
                job.map(JobId).ok_or_else(|| unexpected("ответ без номера"))
            }
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => Err(unexpected(&format!("{other:?}"))),
        }
    }
}

fn unexpected(answer: &str) -> Refusal {
    eprintln!("Ядро ответило на просьбу окна не то: {answer}");
    Refusal::new(RefusalCode::Failed)
}
