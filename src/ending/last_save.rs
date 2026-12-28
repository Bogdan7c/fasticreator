//! Последняя запись проекта. Работа ложится в свой файл, а нельзя туда — копией в личную папку. Звать можно много раз: берегут
//! только то, чего ещё не сберегли, а копия, ставшая ненужной, исчезает.
use super::{Aside, LOOKS_EVERY, say};
use crate::{
    editor::AutosaveScope,
    project_file::{AtomicProjectWriter, DEFAULT_FILE_NAME},
    session::project::{Destination, NotWritten, ProjectHome, has_nothing_to_lose, write},
};
use anyhow::Context as _;
use kernel::{Cause, Host};
use protocol::{FileState, Revision};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{RecvTimeoutError, sync_channel},
    time::{Duration, Instant},
};

/// Можно ли в конце писать в сам файл проекта.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtTheEnd {
    /// Можно всегда: службу запускают с тем, что в конце она сохранит.
    SaveTheFile,
    /// Только если человек включил автосохранение. Выключенное значит: своего файла без просьбы не трогать.
    AskAutosaving,
}

/// Где теперь лежит работа.
#[derive(Debug)]
pub enum Kept {
    /// В своём файле или нигде, если беречь было нечего.
    InFile,
    Aside {
        copy: PathBuf,
        why: WhyAside,
    },
}

/// Почему не в своём файле.
#[derive(Debug, thiserror::Error)]
pub enum WhyAside {
    /// Файла проекту так и не назвали.
    #[error("the project has no file yet")]
    NoFile,
    #[error("saving on its own is off")]
    NotAsked,
    #[error("it was changed while it was being saved")]
    ChangedMeanwhile,
    #[error("the disk does not answer")]
    TooSlow,
    #[error("{0}")]
    NotWritten(NotWritten),
}

pub struct LastSave {
    host: Host,
    home: ProjectHome,
    aside: Option<Aside>,
    own_file: AtTheEnd,
    copy: Option<Copy>,
}

/// Копия, которую мы же и оставили.
struct Copy {
    path: PathBuf,
    version: Revision,
}

impl LastSave {
    pub fn new(host: Host, home: ProjectHome, own_file: AtTheEnd) -> Self {
        Self {
            host,
            home,
            aside: None,
            own_file,
            copy: None,
        }
    }

    /// Куда класть копию. `None` — личной папки у пользователя нет, и беречь работу, которой не место в файле, негде.
    pub fn keep_copies_in(&mut self, aside: Option<Aside>) {
        self.aside = aside;
    }

    /// Бережёт подтверждённое: чей-либо незаконченный жест в него не входит. Диска ждут не дольше `patience`, а когда просят
    /// поторопиться, не ждут вовсе. Ошибка — беречь негде.
    pub fn keep(
        &mut self,
        patience: Duration,
        is_hurried: &dyn Fn() -> bool,
    ) -> anyhow::Result<Kept> {
        let until = Instant::now() + patience;
        let is_over = || Instant::now() >= until || is_hurried();
        let Some(why) = self.save(&is_over) else {
            if let Some(copy) = self.copy.take() {
                Aside::forget(&copy.path);
            }
            return Ok(Kept::InFile);
        };
        let copy = self.keep_aside()?;
        Ok(Kept::Aside { copy, why })
    }

    /// Пишет в свой файл. `None` — всё, что было, в нём лежит.
    fn save(&self, is_over: &dyn Fn() -> bool) -> Option<WhyAside> {
        loop {
            match self.save_once(is_over) {
                // Опередило автосохранение, или за время записи вышла ещё одна правка: пробуют, пока есть время.
                Some(WhyAside::ChangedMeanwhile | WhyAside::NotWritten(NotWritten::Busy))
                    if !is_over() =>
                {
                    std::thread::sleep(LOOKS_EVERY);
                }
                done => return done,
            }
        }
    }

    fn save_once(&self, is_over: &dyn Fn() -> bool) -> Option<WhyAside> {
        // Файл уже пишут: свою запись начнут, когда та кончится.
        while self.host.file_state() == FileState::Saving {
            if is_over() {
                return Some(WhyAside::TooSlow);
            }
            std::thread::sleep(LOOKS_EVERY);
        }
        let may_write = match self.own_file {
            AtTheEnd::SaveTheFile => true,
            AtTheEnd::AskAutosaving => self.home.autosaving().is_on,
        };
        let (host, home) = (self.host.clone(), self.home.clone());
        if has_nothing_to_lose(self.host.file_state()) {
            if may_write {
                // Работа человека в файле; остаться мог один счёт номеров, и без него ничего не пропадёт.
                let _ = in_time(is_over, move || count(&host, &home));
            }
            return None;
        }
        if self.home.path().is_none() {
            return Some(WhyAside::NoFile);
        }
        if !may_write {
            return Some(WhyAside::NotAsked);
        }
        let written = in_time(is_over, move || {
            write(&host, &home, Destination::OwnFile, Cause::kernel())
        });
        match written {
            Some(Ok(())) if has_nothing_to_lose(self.host.file_state()) => None,
            Some(Ok(())) => Some(WhyAside::ChangedMeanwhile),
            Some(Err(why)) => Some(WhyAside::NotWritten(why)),
            None => Some(WhyAside::TooSlow),
        }
    }

    fn keep_aside(&mut self) -> anyhow::Result<PathBuf> {
        let aside = self.aside.as_ref().context("there is no personal folder")?;
        // Версию узнают раньше документа: новая правка между ними попадёт в копию, а копию потом перепишут ещё раз.
        let version = self.host.revision();
        if let Some(copy) = &mut self.copy {
            if copy.version != version {
                aside.write(&self.host.confirmed(), &copy.path)?;
                copy.version = version;
            }
            return Ok(copy.path.clone());
        }
        let own = self.home.path();
        let named = own.as_deref().unwrap_or(Path::new(DEFAULT_FILE_NAME));
        let name = named.file_stem().unwrap_or_default().to_string_lossy();
        let path = aside.keep(&self.host.confirmed(), &name)?;
        self.copy = Some(Copy {
            path: path.clone(),
            version,
        });
        Ok(path)
    }
}

/// Дописывает счёт номеров.
fn count(host: &Host, home: &ProjectHome) {
    let saving = home.begin_autosave(host, AutosaveScope::Counter);
    if let Some(saving) = saving
        && let Err(why) = saving.carry_out(host, &AtomicProjectWriter::new())
    {
        say(format_args!(
            "The counter of numbers was not saved: {why:?}"
        ));
    }
}

/// Делает дело в стороне и ждёт его, пока не пора. `None` — не дождались: зависший диск не должен унести с собой и копию.
fn in_time<Done: Send + 'static>(
    is_over: &dyn Fn() -> bool,
    work: impl FnOnce() -> Done + Send + 'static,
) -> Option<Done> {
    let (tell, told) = sync_channel(1);
    let working = std::thread::Builder::new()
        .name("last-save".to_owned())
        // Не дождались — и рассказывать некому.
        .spawn(move || drop(tell.send(work())));
    if let Err(error) = working {
        say(format_args!("The last save did not start: {error}"));
    }
    loop {
        match told.recv_timeout(LOOKS_EVERY) {
            Ok(done) => return Some(done),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) if is_over() => return None,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
