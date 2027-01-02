//! Уборка среди копий, которые оставили прошлые запуски.
//!
//! Уходит копия, вся работа которой доказанно лежит в файле на постоянном диске ([`proof`](super::super::proof)), и та, которую человек отказался сохранять, а её срок вышел. Решают
//! дважды: сперва издали, потом под замком, и всё, по чему решили, читают заново. Между первым взглядом и замком другое окно успевает и открыть копию, и записать на её место настоящий
//! проект. У проекта пометки «это копия» нет, и уборке он не принадлежит никогда.
//!
//! Делает это поток самого места, уже рассказав, что нашёл: окно уборки не ждёт, как бы медленно диск ни подтверждал файл.
#[cfg(test)]
use super::Step;
use super::{
    Kind, Place, SafePlaces,
    answers::{answers_in, look_at_the_clock},
    asked_files::any_file,
    destinations::destinations_in,
    old_note::OldNote,
};
use crate::{
    project_file::{FoundFile, WorkMarks, file_covers},
    session::project::copies::{Contents, FormerAnswer, Identity},
    terminal::say,
};
use document::disk;
use document::file_lock::FileLock;
use std::{
    collections::BTreeSet,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{RecvTimeoutError, channel},
    },
    time::{Duration, Instant},
};

/// Во сколько раз дольше, чем при поиске, здесь ждут файл проекта. Не настройка: ни один человек этого не ждёт, а большой проект читается дольше первых строк копии.
/// Не дождались бы — лишнюю копию предлагали бы при каждом запуске.
const WAITS_LONGER: u32 = 40;

/// Картина всех мест сразу. Какой ответ отслужил, видно, только когда ответили все.
#[derive(Debug, Clone, Default)]
pub(super) struct Rest(Arc<Mutex<Seen>>);

#[derive(Debug, Default)]
struct Seen {
    /// Сколько мест ещё смотрят.
    left: usize,
    copies: Vec<WorkMarks>,
    /// Какое-то место не ответило: там могут лежать и ещё копии.
    is_partial: bool,
}

impl Rest {
    pub fn begins(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).left += 1;
    }

    /// Место осмотрено и прибрано. `None` — картина неполная или кто-то ещё смотрит.
    fn ends(&self, left_here: Option<Vec<WorkMarks>>) -> Option<Vec<WorkMarks>> {
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        seen.left -= 1;
        match left_here {
            Some(copies) => seen.copies.extend(copies),
            None => seen.is_partial = true,
        }
        (seen.left == 0 && !seen.is_partial).then(|| std::mem::take(&mut seen.copies))
    }
}

impl SafePlaces {
    /// Работа легла в файл: копии, о чьей работе `is_spare` говорит «она там», не нужны, сколько бы запусков их ни оставило. Ждёт не дольше `patience`, а зависшее место
    /// прибирает, когда проснётся, и `is_spare` спросит тогда же.
    pub(in super::super) fn clears(
        &self,
        beside: &[PathBuf],
        patience: Duration,
        is_spare: impl Fn(&WorkMarks) -> bool + Send + Sync + 'static,
    ) {
        let (busy, over) = channel::<()>();
        let (rest, places) = (Rest::default(), self.clone());
        let begins = {
            let rest = rest.clone();
            // Билет — право говорить. Отвечать им нечего: кончились места — кончились и билеты.
            move |_: &Place| {
                rest.begins();
                busy.clone()
            }
        };
        self.tour(beside, begins, move |place, _ticket| {
            place.clears(|_, known| is_spare(&known.work));
            if let Some(left) = rest.ends(place.copies_left()) {
                places.forgets_spare_destinations(&left);
            }
        });
        let until = Instant::now() + patience;
        while let Err(RecvTimeoutError::Timeout) | Ok(()) =
            over.recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            if Instant::now() >= until {
                return;
            }
        }
    }

    /// Ответы, которые не касаются больше ни одной копии.
    fn forgets_spare_answers(&self, left: &[WorkMarks]) {
        for (path, answer) in self
            .known()
            .flat_map(|place| answers_in(&place.folder).known)
        {
            if !left.iter().any(|work| answer.covers(work))
                && let Err(error) = disk::remove_file(path)
            {
                say(format_args!("A spare answer about a copy stays: {error}"));
            }
        }
    }
}

impl Place {
    /// Прибирает за прошлыми запусками. `files` — файлы, в которых работа копий могла уже лежать.
    pub(super) fn tidies_up(&self, places: &SafePlaces, files: &BTreeSet<PathBuf>, rest: &Rest) {
        #[cfg(test)]
        let _ = self.disk.comes_to(Step::TidyUp, &self.folder);
        self.each_copy(sweep);
        self.each_copy(|copy| take_over(copy, places));
        self.clears(|copy, known| {
            places.has_expired(&known.work) || is_in_lasting_file((copy, known), places, files)
        });
        if self.kind != Kind::BesideProject {
            look_at_the_clock(&self.folder, self.now(), self.keeps_discarded);
            destinations_in(&self.folder).forgets_damaged();
        }
        let left = self.copies_left();
        if self.kind == Kind::BesideProject && left.as_ref().is_some_and(Vec::is_empty) {
            let is_empty = || self.copies_left().is_some_and(|left| left.is_empty());
            places.forgets_folder(&self.folder, is_empty);
        }
        if let Some(left) = rest.ends(left) {
            places.forgets_spare_answers(&left);
            places.forgets_spare_destinations(&left);
        }
    }

    fn each_copy(&self, act: impl Fn(&Path)) {
        // Папка не читается — прибирать в ней нечего и некому.
        if let Ok(names) = self.names() {
            self.copies_among(&names).for_each(|copy| act(&copy));
        }
    }

    /// Работа копий, которые здесь лежат. `None` — не узнать.
    ///
    /// Рядом с проектом пустая и пропавшая папки — тоже «не узнать»: диск могли вынуть, и на месте папки осталась пустая точка подключения. Личную папку заводят сами, и нет её —
    /// значит, нет и копий.
    fn copies_left(&self) -> Option<Vec<WorkMarks>> {
        let names = match self.names() {
            Ok(names) if names.is_empty() && self.kind == Kind::BesideProject => return None,
            Ok(names) => names,
            Err(error)
                if error.kind() == ErrorKind::NotFound && self.kind != Kind::BesideProject =>
            {
                BTreeSet::new()
            }
            Err(_) => return None,
        };
        let mut left = Vec::new();
        for copy in self.copies_among(&names) {
            match Contents::at(&copy) {
                Contents::Copy(known) | Contents::Moved(known) => left.push(known.work),
                Contents::NotACopy => {}
                // Копия это или нет, скажет тот запуск, который её прочтёт.
                Contents::Unknown => return None,
            }
        }
        Some(left)
    }

    /// Убирает копии, которые `is_spare`. Открытую, поправленную и чужую на её месте не трогают.
    fn clears(&self, is_spare: impl Fn(&Path, &Identity) -> bool) {
        self.each_copy(|copy| {
            let Some(known) = Identity::of(copy).filter(|known| is_spare(copy, known)) else {
                return;
            };
            #[cfg(test)]
            let _ = self.disk.comes_to(Step::Sweep, copy);
            let Ok(_lock) = FileLock::take(copy) else {
                return;
            };
            // Пока шли к замку, на этом месте могло оказаться что угодно. Копию читают раньше, чем снова спрашивают о файле с той же работой: его ответа ждут, и последним остаётся
            // взгляд на то, та ли это всё ещё копия. Замок останавливает только свои программы.
            let Ok(Some(held)) = FoundFile::at(copy) else {
                return;
            };
            let now = Identity::of(copy).filter(|now| *now == known);
            if !now.is_some_and(|now| is_spare(copy, &now)) || !held.is_still_at(copy) {
                return;
            }
            match disk::remove_file(copy) {
                Ok(()) => OldNote::forget(copy),
                Err(error) => say(format_args!("{} stays: {error}", copy.display())),
            }
        });
    }
}

/// Доказано ли, что вся работа копии лежит в каком-нибудь файле, который её переживёт. Сперва смотрят, стоит ли спрашивать диск дальше; потом — сколько он проживёт и дошёл ли до него
/// файл; и последним, когда ждать больше нечего, файл читают ещё раз.
fn is_in_lasting_file(
    (copy, known): (&Path, &Identity),
    places: &SafePlaces,
    files: &BTreeSet<PathBuf>,
) -> bool {
    let Some(mark) = known.work.own() else {
        return false;
    };
    let mut files = files.clone();
    files.extend(known.former.clone());
    files.extend(places.destinations_of(&known.work));
    let proves = {
        let (places, copy) = (places.clone(), copy.to_owned());
        move |file: &Path| {
            file_covers(file, &mark)
                && places.outlives(file, Some(&copy))
                && file_covers(file, &mark)
        }
    };
    any_file(files, places.files_answer_within * WAITS_LONGER, proves)
}

/// Прежняя сборка записала отказ рядом с копией. Отсюда он живёт там же, где и остальные: иначе срок ему считать не от чего.
fn take_over(copy: &Path, places: &SafePlaces) {
    let known = Identity::of(copy);
    if let Some(known) = known.filter(|known| known.former_answer == Some(FormerAnswer::Discarded))
        && !places.is_answered(&known.work)
    {
        places.are_declined(&known.work);
    }
}

/// Убирает то, что осталось от недописанной копии: пустой файл под её именем и записку, за которой ничего нет.
fn sweep(copy: &Path) {
    // `None` — здесь лежит работа, или не узнать, что лежит.
    let blank = || match disk::metadata(copy) {
        Ok(file) => (file.is_file() && file.len() == 0).then_some(true),
        Err(error) => (error.kind() == ErrorKind::NotFound).then_some(false),
    };
    // Замок берут, только когда и правда есть что убирать: занятой на этот миг копия показалась бы и соседнему окну. А пишут её прямо сейчас — она
    // занята.
    if blank().is_none() {
        return;
    }
    let Ok(_lock) = FileLock::take(copy) else {
        return;
    };
    let is_gone = match blank() {
        Some(true) => disk::remove_file(copy).is_ok(),
        Some(false) => true,
        None => false,
    };
    if is_gone {
        OldNote::forget(copy);
    }
}
