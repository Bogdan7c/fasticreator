//! Последняя запись проекта. Работа ложится в свой файл, а нельзя туда — копией в личную папку. Звать можно много раз: берегут
//! только то, чего ещё не сберегли, а копия, ставшая ненужной, исчезает. Копия, которую сотрёт перезагрузка, работы не сберегла: гасят
//! компьютер как раз сейчас.
//!
//! Диска нигде не ждут без срока: и свой файл, и каждую копию пишет отдельный поток. Собирают их раньше, чем этот срок пойдёт. Зависшая
//! сеть не уносит работу с собой, а вторая просьба системы слышна всегда.
use super::HURRIED_PLACE_ANSWERS_WITHIN;
use crate::{
    editor::AutosaveScope,
    project_file::AtomicProjectWriter,
    refusal_words::not_kept_text,
    session::project::{
        Destination, KeptCopy, LOOKS_EVERY, Lifetime, Lost, NotKept, NotWritten,
        PLACE_ANSWERS_WITHIN, ProjectHome, SafePlaces, Work, has_nothing_to_lose, in_time, within,
    },
    terminal::say,
};
use kernel::{Cause, Host};
use protocol::FileState;
use std::{
    cell::Cell,
    path::PathBuf,
    sync::Arc,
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

/// Почему работу нельзя считать сбережённой.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotSafe {
    /// Её нет нигде, кроме памяти программы.
    Nowhere(NotKept),
    /// Копия есть, но на диск её не взяло ни одно место, и перезагрузка её сотрёт.
    UntilRestart { copy: PathBuf, why: NotKept },
}

/// Срок, который дан диску. Пока файл собирают в памяти, он не идёт: большой проект собирают дольше, чем диск его пишет.
struct DiskTime<'a> {
    until: Cell<Instant>,
    is_hurried: &'a dyn Fn() -> bool,
}

impl<'a> DiskTime<'a> {
    fn given(patience: Duration, is_hurried: &'a dyn Fn() -> bool) -> Self {
        Self {
            until: Cell::new(Instant::now() + patience),
            is_hurried,
        }
    }

    fn is_over(&self) -> bool {
        Instant::now() >= self.until.get() || (self.is_hurried)()
    }

    /// Дело, в котором диск не виноват.
    fn without_the_disk(&self, work: impl FnOnce()) {
        let began = Instant::now();
        work();
        self.until.set(self.until.get() + began.elapsed());
    }
}

pub struct LastSave {
    host: Host,
    /// Он же помнит, в каких копиях лежит работа.
    home: ProjectHome,
    own_file: AtTheEnd,
    /// Записка о том, что работа пропала. Нашлось место — записки не остаётся.
    lost: Option<(PathBuf, Lost)>,
}

impl LastSave {
    pub const fn new(host: Host, home: ProjectHome, own_file: AtTheEnd) -> Self {
        Self {
            host,
            home,
            own_file,
            lost: None,
        }
    }

    /// Бережёт подтверждённое: чей-либо незаконченный жест в него не входит. Своего файла ждут не дольше `patience`, а когда просят
    /// поторопиться, не ждут вовсе. Ошибка — надёжного места не нашлось, и следующий запуск об этом скажет.
    pub fn keep(
        &mut self,
        patience: Duration,
        is_hurried: &dyn Fn() -> bool,
    ) -> Result<Kept, NotSafe> {
        let time = DiskTime::given(patience, is_hurried);
        let place_waits = || match is_hurried() {
            true => HURRIED_PLACE_ANSWERS_WITHIN,
            false => PLACE_ANSWERS_WITHIN,
        };
        let reached = self.home.reached(&self.host);
        let Some(why) = self.save(&time) else {
            let home = self.home.clone();
            within(&place_waits, move || home.is_safe_in_file(reached));
            self.is_settled();
            return Ok(Kept::InFile);
        };
        // С этого мига речь об этой работе и об этих копиях, что бы ни открыли, пока её собирают.
        let work = Arc::new(Work::of(&self.host, &self.home));
        match self.keep_aside(&work, &place_waits) {
            Ok(copy) => {
                self.is_settled();
                Ok(Kept::Aside { copy, why })
            }
            Err(why) => {
                self.note_lost(&work, &why, &place_waits);
                Err(why)
            }
        }
    }

    /// Пропавшей работы больше нет: она сбережена, или человек решил её судьбу сам.
    pub fn is_settled(&mut self) {
        if let Some((note, lost)) = self.lost.take()
            && let Err(error) = SafePlaces::forget_lost(&note, &lost)
        {
            say(format_args!("{} stays: {error}", note.display()));
        }
    }

    /// Пишет в свой файл. `None` — всё, что было, в нём лежит.
    fn save(&self, time: &DiskTime<'_>) -> Option<WhyAside> {
        loop {
            match self.save_once(time) {
                // Опередило автосохранение, или за время записи вышла ещё одна правка: пробуют, пока есть время.
                Some(WhyAside::ChangedMeanwhile | WhyAside::NotWritten(NotWritten::Busy))
                    if !time.is_over() =>
                {
                    std::thread::sleep(LOOKS_EVERY);
                }
                done => return done,
            }
        }
    }

    fn save_once(&self, time: &DiskTime<'_>) -> Option<WhyAside> {
        let is_over = || time.is_over();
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
                let _ = in_time(&is_over, move || count(&host, &home));
            }
            return None;
        }
        if self.home.path().is_none() {
            return Some(WhyAside::NoFile);
        }
        if !may_write {
            return Some(WhyAside::NotAsked);
        }
        // Берегут тот проект, который открыт прямо сейчас, какой бы он ни был.
        let (to, about) = (Destination::OwnFile, host.project_turn());
        let saving = match home.begin_save(&host, to, about, None, Cause::kernel()) {
            Ok(saving) => saving,
            Err(why) => return Some(WhyAside::NotWritten(why.into())),
        };
        if !is_over() {
            time.without_the_disk(|| saving.prepare());
        }
        let written = in_time(&is_over, move || {
            let stored = saving.carry_out(&host, home.writer());
            stored.map_err(NotWritten::from)
        });
        match written {
            Some(Ok(())) if has_nothing_to_lose(self.host.file_state()) => None,
            Some(Ok(())) => Some(WhyAside::ChangedMeanwhile),
            Some(Err(why)) => Some(WhyAside::NotWritten(why)),
            None => Some(WhyAside::TooSlow),
        }
    }

    /// Кладёт копию туда, где она уцелеет. Нет такого места — хотя бы туда, где она доживёт до перезагрузки.
    fn keep_aside(
        &self,
        work: &Arc<Work>,
        patience: &dyn Fn() -> Duration,
    ) -> Result<PathBuf, NotSafe> {
        let why = match self.put(work, Lifetime::Lasting, patience) {
            Ok(copy) => {
                let (path, home) = (copy.path().to_owned(), self.home.clone());
                let work = work.clone();
                within(patience, move || home.is_safe_in_copy(&work, &copy));
                return Ok(path);
            }
            Err(why) => why,
        };
        Err(match self.put(work, Lifetime::UntilRestart, patience) {
            Ok(copy) => NotSafe::UntilRestart {
                copy: copy.path().to_owned(),
                why,
            },
            // Надёжных мест могло не быть вовсе: тогда причина у того, что нашлось.
            Err(other) if why == NotKept::NoPlace => NotSafe::Nowhere(other),
            Err(_) => NotSafe::Nowhere(why),
        })
    }

    fn put(
        &self,
        work: &Arc<Work>,
        wanted: Lifetime,
        patience: &dyn Fn() -> Duration,
    ) -> Result<KeptCopy, NotKept> {
        let kept = self.put_somewhere(work, wanted, patience)?;
        if wanted == Lifetime::Lasting {
            // Записи, ждать которых перестали, узнают об этом, когда проснутся.
            work.is_safe();
        }
        Ok(kept)
    }

    /// Кладёт копию туда, где она проживёт `wanted`. Ошибка — первая: дальше пробовали уже запасные места.
    fn put_somewhere(
        &self,
        work: &Arc<Work>,
        wanted: Lifetime,
        patience: &dyn Fn() -> Duration,
    ) -> Result<KeptCopy, NotKept> {
        let places = self.home.safe_places();
        let mut first = None;
        // Собирают копию раньше, чем начинают ждать диска. Лежит она уже готовой — и собирать нечего.
        if !work.copies().iter().any(|copy| copy.holds(work)) {
            work.prepare();
        }
        // Сначала туда, где эта работа уже лежит. Прежнюю копию за это время могли открыть, поправить или занять другим проектом: тогда её
        // не трогают, а рядом встаёт новая.
        for copy in work.copies() {
            let (home, places) = (self.home.clone(), places.clone());
            let (kept, work) = (copy.clone(), work.clone());
            let take_in = move || {
                let is_wanted = places.lifetime_of(kept.path()) == wanted;
                is_wanted.then(|| home.take_in(&kept, &work)).flatten()
            };
            match within(patience, take_in).unwrap_or(Some(Err(NotKept::TooSlow))) {
                Some(Ok(())) => return Ok(copy.clone()),
                Some(Err(why)) => _ = first.get_or_insert(why),
                None => {}
            }
        }
        let copy = places
            .keep(work, wanted, patience)
            .map_err(|why| first.unwrap_or(why))?;
        self.home.is_kept_in(copy.clone(), work.turn);
        Ok(copy)
    }

    fn note_lost(&mut self, work: &Work, why: &NotSafe, patience: &dyn Fn() -> Duration) {
        let (why, copy) = match why {
            NotSafe::Nowhere(why) => (why, None),
            NotSafe::UntilRestart { copy, why } => (why, Some(copy.clone())),
        };
        let lost = Lost {
            project: work.name().to_owned(),
            why: not_kept_text(why),
            copy,
        };
        if self.lost.as_ref().is_some_and(|(_, known)| *known == lost) {
            return;
        }
        let places = self.home.safe_places();
        let noted = within(patience, {
            let lost = lost.clone();
            move || places.note_lost(&lost)
        });
        if let Some(note) = noted.flatten() {
            // Место для записки нашлось другое — прежняя рассказала бы о той же работе второй раз.
            if self
                .lost
                .as_ref()
                .is_some_and(|(former, _)| *former != note)
            {
                self.is_settled();
            }
            self.lost = Some((note, lost));
        }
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

#[cfg(test)]
#[path = "last_save_tests.rs"]
mod tests;
