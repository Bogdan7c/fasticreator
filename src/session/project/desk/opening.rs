//! Чтение проекта, который открывают вместо нынешнего. Читает его свой поток: зависший диск не держит ни окна, ни человека, который успел
//! передумать. Нынешний проект всё это время цел и открыт, а сменится он, только когда новый прочитан и проверен.
use super::{Person, ProjectDesk, SaveEvent};
use crate::{
    engine::answering::Answering,
    project_file::LoadError,
    session::project::{Leaving, NotKept, ProjectFile, ProjectHome, PutAside, Wanted},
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

/// Прочитанное и то, с чем расстанутся ради него: отложенную копию сверяют последней, когда читать больше нечего.
struct Answer {
    read: Result<Box<ProjectFile>, LoadError>,
    leaving: Result<Leaving, NotKept>,
}

/// Файл, который читают.
struct Reading {
    path: PathBuf,
    since: Instant,
    /// Копия, которую отложили ради этого файла. Передумают — она останется при проекте.
    aside: Option<PutAside>,
    answer: Receiver<Answer>,
    look: Look,
}

/// Который раз смотрят на отложенную копию.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    First,
    /// Дальше не переспрашивают, как бы медленно окно ни рисовало: копию сверят ещё и после смены проекта, пока работа в памяти.
    Last,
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
    fn give_up(&mut self, home: &ProjectHome) -> Option<Option<PutAside>> {
        let Reading { aside, answer, .. } = self.now.take()?;
        home.chore(move |_| drop(answer));
        Some(aside)
    }

    /// Начинает читать. Прежнее чтение больше никому не нужно, чем бы оно ни кончилось, и ждать его незачем, даже если файл тот же: зависший поток
    /// держит только себя, а замок у них общий ([`ProjectHome::read`]). `leaving` — с чем согласились расстаться: всё, что появится за время чтения, в согласие не входит.
    fn begin(&mut self, home: &ProjectHome, wanted: Wanted, leaving: Leaving) -> Result<(), Error> {
        self.give_up(home);
        let (path, aside) = (wanted.path.clone(), leaving.aside().cloned());
        let reader = home.clone();
        let answer = self.in_a_thread(move || {
            let read = reader.read(wanted).map(Box::new);
            reader.answer(read, leaving)
        })?;
        self.now = Some(Reading {
            path,
            since: Instant::now(),
            aside,
            answer,
            look: Look::First,
        });
        Ok(())
    }

    /// Прочитанное ждало окна, и взгляд на копию успел устареть: сверяет её ещё раз. Поток не дали — остаётся сверка после смены проекта.
    fn looks_again(
        &mut self,
        home: &ProjectHome,
        path: PathBuf,
        read: Box<ProjectFile>,
        leaving: Leaving,
    ) -> Result<(), Error> {
        let aside = leaving.aside().cloned();
        let reader = home.clone();
        let answer = self.in_a_thread(move || reader.answer(Ok(read), leaving))?;
        self.now = Some(Reading {
            path,
            since: Instant::now(),
            aside,
            answer,
            look: Look::Last,
        });
        Ok(())
    }

    fn in_a_thread(
        &self,
        work: impl FnOnce() -> Answer + Send + 'static,
    ) -> Result<Receiver<Answer>, Error> {
        let (tell, answer) = channel();
        let telling = Answering::new(tell, self.wake.clone());
        std::thread::Builder::new()
            .name("project-reader".to_owned())
            // Передумали — рассказывать некому, и файл здесь же отпустят.
            .spawn(move || telling.answer(work()))?;
        Ok(answer)
    }
}

impl ProjectHome {
    /// Не прочлось — расставаться незачем, и копию не трогают.
    fn answer(&self, read: Result<Box<ProjectFile>, LoadError>, leaving: Leaving) -> Answer {
        let leaving = match &read {
            Ok(_) => self.keeps_the_promise(leaving),
            Err(_) => Ok(leaving),
        };
        Answer { read, leaving }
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
        if let Some(aside) = self.reader.give_up(&self.home) {
            let copy = self.is_not_opened(aside);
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
        let (path, aside) = (wanted.path.clone(), leaving.aside().cloned());
        if let Err(error) = self.reader.begin(&self.home, wanted, leaving) {
            let (path, kind) = (path.clone(), error.kind());
            let error = LoadError::Read {
                path: path.clone(),
                kind,
            };
            self.has_not_read(path, error, aside, events);
        }
    }

    /// Разбирает прочитанное, если оно уже есть.
    pub(super) fn follow_reading(&mut self, events: &mut Vec<SaveEvent>) {
        let answer = self.reader.now.as_ref().map(|now| now.answer.try_recv());
        let answer = match answer {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(answer)) => Some(answer),
            // Чтение сорвалось: проект внутри такой, что программа с ним не справилась.
            Some(Err(TryRecvError::Disconnected)) => None,
        };
        let Some(Reading {
            path, aside, look, ..
        }) = self.reader.now.take()
        else {
            return;
        };
        let Some(Answer { read, leaving }) = answer else {
            let kind = ErrorKind::InvalidData;
            let error = LoadError::Read {
                path: path.clone(),
                kind,
            };
            return self.has_not_read(path, error, aside, events);
        };
        let file = match read {
            Ok(file) => file,
            Err(error) => return self.has_not_read(path, error, aside, events),
        };
        match leaving {
            Ok(leaving) if leaving.is_out_of_date() && look == Look::First => {
                self.looks_again(path, file, leaving, events)
            }
            Ok(leaving) => events.push(SaveEvent::ProjectOpened { file, leaving }),
            // Своей версии больше нет нигде, кроме памяти: открывать чужую поверх неё нельзя.
            Err(why) => {
                self.is_not_opened(None);
                self.home.chore(move |_| drop(file));
                events.push(SaveEvent::VersionNotKept { why });
            }
        }
    }

    fn looks_again(
        &mut self,
        path: PathBuf,
        file: Box<ProjectFile>,
        leaving: Leaving,
        events: &mut Vec<SaveEvent>,
    ) {
        let aside = leaving.aside().cloned();
        if let Err(error) = self
            .reader
            .looks_again(&self.home, path.clone(), file, leaving)
        {
            let kind = error.kind();
            let error = LoadError::Read {
                path: path.clone(),
                kind,
            };
            self.has_not_read(path, error, aside, events);
        }
    }

    /// Человеку говорят оба итога: что открыть не вышло и что стало с его работой, если её успели отложить.
    fn has_not_read(
        &mut self,
        path: PathBuf,
        error: LoadError,
        aside: Option<PutAside>,
        events: &mut Vec<SaveEvent>,
    ) {
        let kept = self.is_not_opened(aside);
        events.push(SaveEvent::OpenFailed { path, error, kept });
    }

    /// Согласие расстаться с работой давали ради этого файла, и вместе с ним оно кончилось. Работа осталась при человеке, а её копия — при проекте:
    /// её приберут, когда работа ляжет в свой файл. Отдаёт путь этой копии.
    fn is_not_opened(&mut self, aside: Option<PutAside>) -> Option<PathBuf> {
        self.parted_at = None;
        self.has_refused_to_save = false;
        let aside = aside?;
        let copy = aside.copy().path().to_owned();
        self.home.chore(move |home| home.stays_with(&aside));
        Some(copy)
    }

    /// Проект вот-вот сменят. Если его работу отложили копией, об этой копии расскажут, когда она переживёт и саму смену.
    pub fn is_about_to_leave(&mut self, leaving: &mut Leaving) {
        if leaving.aside().is_none() {
            return;
        }
        let (tell, told) = channel();
        // Споткнётся тот, кто сверяет, — окно узнает и об этом.
        let telling = Answering::new(tell, self.wake.clone());
        leaving.is_heard_by(move |kept| telling.answer(kept));
        self.parted_copy = Some(told);
    }

    /// Проект не сменили: рассказывать не о чем.
    pub fn has_not_left(&mut self) {
        self.parted_copy = None;
    }

    pub(super) fn follow_parted_copy(&mut self, events: &mut Vec<SaveEvent>) {
        let Some(told) = &self.parted_copy else {
            return;
        };
        let kept = match told.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(kept) => kept,
            // Тот, кто сверял, упал: лежит ли копия, неизвестно, и обещать этого нельзя.
            Err(TryRecvError::Disconnected) => Err(NotKept::TooSlow),
        };
        self.parted_copy = None;
        events.push(match kept {
            Ok(copy) => SaveEvent::VersionKept { copy },
            Err(why) => SaveEvent::VersionIsLost { why },
        });
    }
}
