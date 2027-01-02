//! Чтение проекта, который открывают вместо нынешнего. Читает его свой поток: зависший диск не держит ни окна, ни человека, который успел
//! передумать. Нынешний проект всё это время цел и открыт, а сменится он, только когда новый прочитан и проверен.
use super::{Person, ProjectDesk, SaveEvent};
use crate::{
    engine::answering::Answering,
    project_file::LoadError,
    session::project::{Leaving, ProjectFile, ProjectHome, PutAside, Wanted},
};
use kernel::NoEdits;
use media_engine::playback::Wake;
use std::{
    io::{Error, ErrorKind},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::Instant,
};

/// Что сейчас открывают: об этом говорят человеку, если дело затянулось.
#[derive(Debug, Clone, Copy)]
pub struct Opening<'a> {
    pub path: &'a Path,
    pub since: Instant,
}

type Answer = Result<ProjectFile, LoadError>;

/// Файл, который читают.
struct Reading {
    path: PathBuf,
    since: Instant,
    /// С чем согласились расстаться, когда попросили его открыть. Всё, что появится за время чтения, в согласие не входит.
    leaving: Leaving,
    answer: Receiver<Answer>,
}

/// Тот, кто читает.
pub(super) struct Reader {
    wake: Wake,
    now: Option<Reading>,
}

impl Reader {
    /// `wake` зовут, когда прочитано или читать больше некому.
    pub const fn waking(wake: Wake) -> Self {
        Self { wake, now: None }
    }

    pub const fn is_reading(&self) -> bool {
        self.now.is_some()
    }

    /// Проекта, вместо которого открывали, больше нет: опоздавшее прочитанное никуда не пойдёт.
    pub fn is_not_needed(&mut self, home: &ProjectHome) {
        self.give_up(home);
    }

    /// Бросает чтение. Прочитанное могло уже прийти, а отпустить его файл — тоже дело диска, и делают это в стороне.
    fn give_up(&mut self, home: &ProjectHome) -> Option<Leaving> {
        let Reading {
            leaving, answer, ..
        } = self.now.take()?;
        home.chore(move |_| drop(answer));
        Some(leaving)
    }

    /// Начинает читать. Прежнее чтение больше никому не нужно, чем бы оно ни кончилось, и ждать его незачем, даже если файл тот же: зависший поток
    /// держит только себя, а замок у них общий ([`ProjectHome::read`]).
    fn begin(&mut self, home: ProjectHome, wanted: Wanted) -> Result<Receiver<Answer>, Error> {
        self.give_up(&home);
        let (tell, answer) = channel();
        let telling = Answering::new(tell, self.wake.clone());
        std::thread::Builder::new()
            .name("project-reader".to_owned())
            // Передумали — рассказывать некому, и файл здесь же отпустят.
            .spawn(move || telling.answer(home.read(wanted)))?;
        Ok(answer)
    }
}

impl ProjectDesk {
    /// Какой проект сейчас открывают. `None` — никакой.
    pub fn opening(&self) -> Option<Opening<'_>> {
        self.reader.now.as_ref().map(|reading| Opening {
            path: &reading.path,
            since: reading.since,
        })
    }

    /// Человек передумал открывать: проект остаётся прежним, а его работа — при нём.
    pub fn stop_opening(&mut self, events: &mut Vec<SaveEvent>) {
        if let Some(leaving) = self.reader.give_up(&self.home) {
            let copy = self.is_not_opened(&leaving);
            events.extend(copy.map(|copy| SaveEvent::CopyStays { copy }));
        }
    }

    /// Читает проект, чтобы открыть его. Не прочитается — открыт останется нынешний.
    pub fn read(&mut self, wanted: Wanted, person: &dyn Person, events: &mut Vec<SaveEvent>) {
        let agreed = self.agreed(person);
        self.read_leaving(agreed.into(), wanted, events);
    }

    /// То же, а своя версия уже лежит в стороне.
    pub(super) fn read_having_kept(
        &mut self,
        aside: PutAside,
        wanted: Wanted,
        events: &mut Vec<SaveEvent>,
    ) {
        self.read_leaving(aside.into(), wanted, events);
    }

    fn read_leaving(&mut self, leaving: Leaving, wanted: Wanted, events: &mut Vec<SaveEvent>) {
        // Пока файл читают, правка чужой программы заставила бы начинать заново.
        self.host.refuse_edits(NoEdits::Parting);
        let path = wanted.path.clone();
        match self.reader.begin(self.home.clone(), wanted) {
            Ok(answer) => {
                self.reader.now = Some(Reading {
                    path,
                    since: Instant::now(),
                    leaving,
                    answer,
                });
            }
            Err(error) => {
                let (path, kind) = (path.clone(), error.kind());
                let error = LoadError::Read {
                    path: path.clone(),
                    kind,
                };
                self.has_not_read(path, error, &leaving, events);
            }
        }
    }

    /// Разбирает прочитанное, если оно уже есть.
    pub(super) fn follow_reading(&mut self, events: &mut Vec<SaveEvent>) {
        let answer = self.reader.now.as_ref().map(|now| now.answer.try_recv());
        let read = match answer {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(read)) => Some(read),
            // Чтение сорвалось: проект внутри такой, что программа с ним не справилась.
            Some(Err(TryRecvError::Disconnected)) => None,
        };
        let Some(Reading { path, leaving, .. }) = self.reader.now.take() else {
            return;
        };
        let broken = || LoadError::Read {
            path: path.clone(),
            kind: ErrorKind::InvalidData,
        };
        match read.unwrap_or_else(|| Err(broken())) {
            Ok(file) => events.push(SaveEvent::ProjectOpened {
                file: Box::new(file),
                leaving,
            }),
            Err(error) => self.has_not_read(path, error, &leaving, events),
        }
    }

    /// Человеку говорят оба итога: что открыть не вышло и что стало с его работой, если её успели отложить.
    fn has_not_read(
        &mut self,
        path: PathBuf,
        error: LoadError,
        leaving: &Leaving,
        events: &mut Vec<SaveEvent>,
    ) {
        let kept = self.is_not_opened(leaving);
        events.push(SaveEvent::OpenFailed { path, error, kept });
    }

    /// Согласие расстаться с работой давали ради этого файла, и вместе с ним оно кончилось. Работа осталась при человеке, а её копия — при проекте:
    /// её приберут, когда работа ляжет в свой файл. Отдаёт путь этой копии.
    fn is_not_opened(&mut self, leaving: &Leaving) -> Option<PathBuf> {
        self.parted_at = None;
        self.has_refused_to_save = false;
        if let Some(aside) = leaving.aside.clone() {
            self.home.chore(move |home| home.stays_with(&aside));
        }
        leaving.kept_copy().map(Path::to_owned)
    }
}
