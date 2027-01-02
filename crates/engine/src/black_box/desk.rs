//! Фоновая работа чёрного ящика: разбор рассказов и запись отчёта. Окно только просит и забирает ответы.

use super::{
    incident::Told,
    journey::{self, Opened},
    papers::Papers,
    report::ReportDraft,
    signals,
};
use crate::answering::Answering;
use media_engine::playback::Wake;
use recorder::{Cancel, Fired, FlightRecorder, FragmentId, FragmentNotReady};
use std::{
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

/// Почему отчёт не записан.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportRefusal {
    /// По этому пути уже что-то лежит: отчёт ничего не затирает.
    TargetIsTaken,
    /// Фрагмент освобождён или его время ещё не закончилось.
    Unavailable(FragmentNotReady),
    /// Выбрано больше, чем разрешено настройкой.
    TooLarge {
        limit_bytes: u64,
    },
    Failed(String),
}

pub(super) enum Job {
    Read(Vec<(FragmentId, Fired)>),
    /// Человек открыл происшествие: нужен его путь.
    Open(FragmentId, Fired),
    /// Собрать черновик отчёта: на диск это ничего не пишет.
    Prepare {
        id: FragmentId,
        story: String,
    },
    Save {
        draft: Box<ReportDraft>,
        target: PathBuf,
    },
}

pub(super) enum Answer {
    /// `None` — рассказа об этом фрагменте получить нельзя.
    Read(Vec<(FragmentId, Option<Told>)>),
    Opened(FragmentId, Opened),
    Prepared(Result<Box<ReportDraft>, ReportRefusal>),
    /// Черновик возвращается, если записать его не вышло: выбирать заново не придётся.
    Saved(Result<PathBuf, (ReportRefusal, Box<ReportDraft>)>),
}

/// Кого будить ответом. Чёрный ящик заводят раньше окна, поэтому имя впишут потом, а до тех пор будить и некого.
#[derive(Clone, Default)]
struct Listener(Arc<Mutex<Option<Wake>>>);

impl Listener {
    fn is(&self, wake: Wake) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(wake);
    }

    fn wake(&self) {
        // Зовут без замка: что сделает разбуженный, здесь не знают.
        let wake = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

pub(super) struct Desk {
    listener: Listener,
    jobs: Option<Sender<Job>>,
    pub answers: Receiver<Answer>,
    /// Закрывается, когда поток вышел.
    finished: Receiver<()>,
    cancel: Cancel,
}

impl Desk {
    pub fn open(flight: Arc<FlightRecorder>, papers: Papers) -> io::Result<Self> {
        let (jobs, asked) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        let listener = Listener::default();
        let answering = Answering::new(answer, {
            let listener = listener.clone();
            Arc::new(move || listener.wake())
        });
        let (leaving, finished) = mpsc::channel::<()>();
        let cancel = Cancel::new();
        let cancelled = cancel.clone();
        thread::Builder::new()
            .name("black-box-desk".into())
            .spawn(move || {
                serve((&flight, &papers), &asked, &answering, &cancelled);
                // Порядок важен: знак «вышел» подаётся, только когда рекордер уже отпущен, иначе
                // остановка не смогла бы забрать его себе и дописать журнал.
                drop(flight);
                drop(leaving);
            })?;
        Ok(Self {
            listener,
            jobs: Some(jobs),
            answers,
            finished,
            cancel,
        })
    }

    /// Стол, чей поток уже упал.
    #[cfg(test)]
    pub fn fallen() -> Self {
        Self {
            listener: Listener::default(),
            jobs: Some(mpsc::channel().0),
            answers: mpsc::channel().1,
            finished: mpsc::channel().1,
            cancel: Cancel::new(),
        }
    }

    /// Кого будить, когда пришёл ответ.
    pub fn wakes(&self, wake: Wake) {
        self.listener.is(wake);
    }

    /// Отвечать некому, и посмотреть на это пора тому, кто ждёт: канал с ответами закрыт.
    pub fn tells_it_is_gone(&self) {
        self.listener.wake();
    }

    /// `false` — поток уже не работает, и ответа не будет.
    pub fn ask(&self, job: Job) -> bool {
        self.jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(job).is_ok())
    }

    /// Просит поток закончить и ждёт его не дольше `patience`: зависший диск не должен держать окно.
    pub fn close(&mut self, patience: Duration) {
        self.cancel.cancel();
        self.jobs = None;
        if self.finished.recv_timeout(patience) == Err(mpsc::RecvTimeoutError::Timeout) {
            eprintln!("black box: фоновая работа не кончилась вовремя, окно её не ждёт");
        }
    }
}

fn serve(
    (flight, papers): (&FlightRecorder, &Papers),
    asked: &Receiver<Job>,
    answering: &Answering<Answer>,
    cancel: &Cancel,
) {
    let signals = signals::table();
    for job in asked {
        let reply = match job {
            Job::Read(fragments) => Answer::Read(
                fragments
                    .into_iter()
                    .map(|(id, fired)| {
                        let story = flight.fragment(id).ok();
                        (id, story.map(|story| Told::of(&story, fired, &signals)))
                    })
                    .collect(),
            ),
            Job::Open(id, fired) => {
                let story = flight.fragment(id);
                let told = story.map(|story| Opened::Told(journey::read(&story, fired)));
                Answer::Opened(id, told.unwrap_or(Opened::Gone))
            }
            Job::Prepare { id, story } => {
                let draft = ReportDraft::prepare((flight, papers), id, story, cancel);
                Answer::Prepared(draft.map(Box::new))
            }
            Job::Save { draft, target } => Answer::Saved(match draft.save(&target, cancel) {
                Ok(saved) => Ok(saved.path),
                Err(refusal) => Err((refusal, draft)),
            }),
        };
        answering.answer(reply);
    }
}
