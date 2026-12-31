//! Чтение проекта, который открывают вместо нынешнего. Читает его свой поток: зависший диск не держит ни окна, ни человека, который успел
//! передумать. Нынешний проект всё это время цел и открыт, а сменится он, только когда новый прочитан и проверен.
use super::{Person, ProjectDesk, SaveEvent};
use crate::{
    project_file::LoadError,
    session::project::{KeptCopy, ProjectFile, ProjectHome},
};
use kernel::{NoEdits, Parting};
use std::{
    io::{Error, ErrorKind},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, sync_channel},
    thread::JoinHandle,
    time::Instant,
};

/// Что сейчас открывают: об этом говорят человеку, если дело затянулось.
#[derive(Debug, Clone, Copy)]
pub struct Opening<'a> {
    pub path: &'a Path,
    pub since: Instant,
}

/// Файл, который читают.
struct Reading {
    path: PathBuf,
    since: Instant,
    /// С чем согласились расстаться, когда попросили его открыть. Всё, что появится за время чтения, в согласие не входит.
    parting: Parting,
    /// Своя версия, которую ради этого файла отложили копией.
    kept: Option<KeptCopy>,
    answer: Receiver<Result<ProjectFile, LoadError>>,
}

/// Тот, кто читает.
#[derive(Default)]
pub(super) struct Reader {
    now: Option<Reading>,
    /// Потоки, которые ещё читают, в том числе и то, что больше не нужно.
    threads: Vec<(PathBuf, JoinHandle<()>)>,
}

impl Reader {
    pub const fn is_reading(&self) -> bool {
        self.now.is_some()
    }

    /// Проекта, вместо которого открывали, больше нет: опоздавшее прочитанное никуда не пойдёт.
    pub fn is_not_needed(&mut self) {
        self.now = None;
    }

    /// Начинает читать. Прежнее чтение больше никому не нужно, чем бы оно ни кончилось.
    fn begin(
        &mut self,
        home: ProjectHome,
        path: PathBuf,
        parting: Parting,
        kept: Option<KeptCopy>,
    ) -> Result<(), Error> {
        self.now = None;
        self.threads.retain(|(_, thread)| !thread.is_finished());
        // Прочитанный файл сразу наш, и брошенное чтение отпустит его, только когда кончится. Не дождись его — и человеку сказали бы, что
        // файл открыт в другом окне.
        let same_file = self.threads.extract_if(.., |(other, _)| *other == path);
        let former: Vec<_> = same_file.map(|(_, thread)| thread).collect();
        let (tell, answer) = sync_channel(1);
        let asked = path.clone();
        let thread = std::thread::Builder::new()
            .name("project-reader".to_owned())
            .spawn(move || {
                for thread in former {
                    // Сорвалось прежнее чтение или нет, это уже не важно.
                    let _ = thread.join();
                }
                // Передумали — рассказывать некому, и файл здесь же отпустят.
                drop(tell.send(home.read(asked)));
            })?;
        self.threads.push((path.clone(), thread));
        self.now = Some(Reading {
            path,
            since: Instant::now(),
            parting,
            kept,
            answer,
        });
        Ok(())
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
    pub fn stop_opening(&mut self) {
        if let Some(reading) = self.reader.now.take() {
            self.is_not_opened(reading.parting, reading.kept);
        }
    }

    /// Читает проект, чтобы открыть его. Не прочитается — открыт останется нынешний.
    pub fn read(&mut self, path: PathBuf, person: &dyn Person, events: &mut Vec<SaveEvent>) {
        self.read_having_kept(None, path, person, events);
    }

    /// То же, а своя версия уже лежит в стороне.
    pub(super) fn read_having_kept(
        &mut self,
        kept: Option<KeptCopy>,
        path: PathBuf,
        person: &dyn Person,
        events: &mut Vec<SaveEvent>,
    ) {
        // Пока файл читают, правка чужой программы заставила бы начинать заново.
        self.host.refuse_edits(NoEdits::Parting);
        let parting = self.agreed(person);
        let begun = self
            .reader
            .begin(self.home.clone(), path.clone(), parting, kept.clone());
        if let Err(error) = begun {
            let kind = error.kind();
            let error = LoadError::Read {
                path: path.clone(),
                kind,
            };
            events.push(SaveEvent::OpenFailed { path, error });
            self.is_not_opened(parting, kept);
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
        let Some(Reading {
            path,
            parting,
            kept,
            ..
        }) = self.reader.now.take()
        else {
            return;
        };
        let broken = || LoadError::Read {
            path: path.clone(),
            kind: ErrorKind::InvalidData,
        };
        match read.unwrap_or_else(|| Err(broken())) {
            Ok(file) => {
                events.push(SaveEvent::ProjectOpened {
                    file: Box::new(file),
                    parting,
                });
                let copy = kept.map(|copy| copy.path().to_owned());
                events.extend(copy.map(|copy| SaveEvent::VersionKept { copy }));
            }
            Err(error) => {
                events.push(SaveEvent::OpenFailed { path, error });
                self.is_not_opened(parting, kept);
            }
        }
    }

    /// Согласие расстаться с работой давали ради этого файла, и вместе с ним оно кончилось. Работа осталась при человеке, поэтому её
    /// копия — уже не то, с чем расстались: её приберут, когда работа ляжет в свой файл.
    fn is_not_opened(&mut self, parting: Parting, kept: Option<KeptCopy>) {
        self.parted_at = None;
        self.has_refused_to_save = false;
        if let Some(copy) = kept {
            self.home.is_kept_in(copy, parting.project);
        }
    }
}
