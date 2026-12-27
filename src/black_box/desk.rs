//! Фоновая работа чёрного ящика: разбор рассказов и запись отчёта. Окно только просит и забирает ответы.

use super::{evidence::ProgramFacts, incident::Told, signals};
use recorder::{Cancel, ExportError, Fired, FlightRecorder, Folders, FragmentId};
use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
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
    Unavailable,
    Failed(String),
}

pub(super) enum Job {
    Read(Vec<(FragmentId, Fired)>),
    Save {
        id: FragmentId,
        target: PathBuf,
        facts: ProgramFacts,
    },
}

pub(super) enum Answer {
    /// `None` — рассказа об этом фрагменте получить нельзя.
    Read(Vec<(FragmentId, Option<Told>)>),
    Saved(Result<PathBuf, ReportRefusal>),
}

pub(super) struct Desk {
    jobs: Option<Sender<Job>>,
    pub answers: Receiver<Answer>,
    /// Закрывается, когда поток вышел.
    finished: Receiver<()>,
    cancel: Cancel,
}

impl Desk {
    pub fn open(flight: Arc<FlightRecorder>) -> io::Result<Self> {
        let (jobs, asked) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        let (leaving, finished) = mpsc::channel::<()>();
        let cancel = Cancel::new();
        let cancelled = cancel.clone();
        thread::Builder::new()
            .name("black-box-desk".into())
            .spawn(move || {
                serve(&flight, &asked, &answer, &cancelled);
                // Порядок важен: знак «вышел» подаётся, только когда рекордер уже отпущен, иначе
                // остановка не смогла бы забрать его себе и дописать журнал.
                drop(flight);
                drop(leaving);
            })?;
        Ok(Self {
            jobs: Some(jobs),
            answers,
            finished,
            cancel,
        })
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

fn serve(flight: &FlightRecorder, asked: &Receiver<Job>, answer: &Sender<Answer>, cancel: &Cancel) {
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
            Job::Save { id, target, facts } => {
                Answer::Saved(save(flight, id, target, facts, cancel))
            }
        };
        // Некому отвечать — редактор закрывается.
        if answer.send(reply).is_err() {
            return;
        }
    }
}

fn save(
    flight: &FlightRecorder,
    id: FragmentId,
    target: PathBuf,
    facts: ProgramFacts,
    cancel: &Cancel,
) -> Result<PathBuf, ReportRefusal> {
    let draft = flight
        .draft(id, Arc::new(facts))
        .map_err(|error| match error {
            recorder::DraftError::Fragment(_) => ReportRefusal::Unavailable,
            error => ReportRefusal::Failed(error.to_string()),
        })?;
    match draft.export(&target, &Folders, cancel) {
        Ok(exported) => Ok(exported.path),
        Err(ExportError::TargetIsTaken) => Err(ReportRefusal::TargetIsTaken),
        Err(error) => Err(ReportRefusal::Failed(error.to_string())),
    }
}
