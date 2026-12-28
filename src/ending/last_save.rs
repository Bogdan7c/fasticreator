//! Последняя запись проекта. Работа ложится в свой файл, а нельзя туда — копией в личную папку. Звать можно много раз: берегут
//! только то, чего ещё не сберегли, а копия, ставшая ненужной, исчезает.
//!
//! Диска нигде не ждут без срока: и свой файл, и каждую копию пишет отдельный поток. Зависшая сеть не уносит работу с собой, а
//! вторая просьба системы слышна всегда.
use super::{HURRIED_PLACE_ANSWERS_WITHIN, LOOKS_EVERY, PLACE_ANSWERS_WITHIN};
use crate::{
    editor::AutosaveScope,
    project_file::AtomicProjectWriter,
    refusal_words::not_kept_text,
    session::project::{
        Destination, KeptCopy, Lost, NotKept, NotWritten, ProjectHome, Work, has_nothing_to_lose,
        write,
    },
    terminal::say,
};
use kernel::{Cause, Host};
use protocol::{FileState, Revision};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{RecvTimeoutError, sync_channel},
    },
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
    own_file: AtTheEnd,
    copy: Option<Copy>,
    /// Записка о том, что работа пропала. Нашлось место — записки не остаётся.
    lost: Option<PathBuf>,
}

/// Копия, в которой лежит работа.
struct Copy {
    kept: KeptCopy,
    /// `None` — из этой копии проект открыли, и нынешнего в ней ещё нет.
    version: Option<Revision>,
}

impl LastSave {
    pub const fn new(host: Host, home: ProjectHome, own_file: AtTheEnd) -> Self {
        Self {
            host,
            home,
            own_file,
            copy: None,
            lost: None,
        }
    }

    /// Бережёт подтверждённое: чей-либо незаконченный жест в него не входит. Своего файла ждут не дольше `patience`, а когда просят
    /// поторопиться, не ждут вовсе. Ошибка — работы нет нигде, кроме памяти, и следующий запуск об этом скажет.
    pub fn keep(
        &mut self,
        patience: Duration,
        is_hurried: &dyn Fn() -> bool,
    ) -> Result<Kept, NotKept> {
        let until = Instant::now() + patience;
        let is_over = || Instant::now() >= until || is_hurried();
        let Some(why) = self.save(&is_over) else {
            if let Some(copy) = self.copy.take() {
                in_time(&waits_for_place(is_hurried), move || {
                    copy.kept.is_not_needed();
                });
            }
            self.is_settled();
            return Ok(Kept::InFile);
        };
        match self.keep_aside(is_hurried) {
            Ok(copy) => {
                self.is_settled();
                Ok(Kept::Aside { copy, why })
            }
            Err(why) => {
                self.note_lost(&why, is_hurried);
                Err(why)
            }
        }
    }

    /// Пропавшей работы больше нет: она сбережена, или человек решил её судьбу сам.
    pub fn is_settled(&mut self) {
        if let Some(note) = self.lost.take()
            && let Err(error) = std::fs::remove_file(&note)
        {
            say(format_args!("{} stays: {error}", note.display()));
        }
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

    /// Кладёт копию туда, где получится. Ошибка — первая: дальше пробовали уже запасные места.
    fn keep_aside(&mut self, is_hurried: &dyn Fn() -> bool) -> Result<PathBuf, NotKept> {
        // Проект открыли из копии: в неё же он и вернётся.
        let rescued = || {
            let kept = self.home.rescued_from()?;
            let version = None;
            Some(Copy { kept, version })
        };
        let former = self.copy.take().or_else(rescued);
        if let Some(copy) = &former
            && copy.version == Some(self.host.revision())
        {
            let path = copy.kept.path().to_owned();
            self.copy = former;
            return Ok(path);
        }
        let work = Arc::new(Work::of(&self.host, &self.home));
        let version = Some(work.version);
        let mut first = None;
        // Прежнюю копию за это время могли открыть и поправить. Тогда её не трогают, а рядом встаёт новая.
        if let Some(Copy { kept, .. }) = former {
            let (copy, work) = (kept.clone(), work.clone());
            let renewed = in_time(&waits_for_place(is_hurried), move || copy.renew(&work));
            match renewed.unwrap_or(Err(NotKept::TooSlow)) {
                Ok(()) => {
                    let path = kept.path().to_owned();
                    self.copy = Some(Copy { kept, version });
                    return Ok(path);
                }
                Err(why) => first = Some(why),
            }
        }
        for place in self.home.safe_places().in_order(&work) {
            let work = work.clone();
            let kept = in_time(&waits_for_place(is_hurried), move || place.keep(&work));
            match kept.unwrap_or(Err(NotKept::TooSlow)) {
                Ok(kept) => {
                    let path = kept.path().to_owned();
                    self.copy = Some(Copy { kept, version });
                    return Ok(path);
                }
                Err(why) => _ = first.get_or_insert(why),
            }
        }
        Err(first.unwrap_or(NotKept::NoPlace))
    }

    fn note_lost(&mut self, why: &NotKept, is_hurried: &dyn Fn() -> bool) {
        if self.lost.is_some() {
            return;
        }
        let lost = Lost {
            project: Work::of(&self.host, &self.home).name().to_owned(),
            why: not_kept_text(why),
        };
        let places = self.home.safe_places();
        let noted = in_time(&waits_for_place(is_hurried), move || {
            places.note_lost(&lost)
        });
        self.lost = noted.flatten();
    }
}

/// Сколько ещё ждать одного места, если начали сейчас.
fn waits_for_place(is_hurried: &dyn Fn() -> bool) -> impl Fn() -> bool {
    let began = Instant::now();
    move || {
        let patience = match is_hurried() {
            true => HURRIED_PLACE_ANSWERS_WITHIN,
            false => PLACE_ANSWERS_WITHIN,
        };
        began.elapsed() >= patience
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
pub fn in_time<Done: Send + 'static>(
    is_over: &dyn Fn() -> bool,
    work: impl FnOnce() -> Done + Send + 'static,
) -> Option<Done> {
    let (tell, told) = sync_channel(1);
    let working = std::thread::Builder::new()
        .name("disk-in-time".to_owned())
        // Не дождались — и рассказывать некому.
        .spawn(move || drop(tell.send(work())));
    if let Err(error) = working {
        say(format_args!("The disk was not asked: {error}"));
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
