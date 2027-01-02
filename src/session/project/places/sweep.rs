//! Уборка среди копий, которые оставили прошлые запуски.
//!
//! Уходит копия, вся работа которой есть в файле проекта, и та, о которой человек решил, а её срок вышел. Решают дважды: сперва издали, потом под замком, и всё, по чему
//! решили, читают заново. Между первым взглядом и замком другое окно успевает и открыть копию, и записать на её место настоящий проект. У проекта пометки «это копия» нет, и
//! уборке он не принадлежит никогда.
#[cfg(test)]
use super::Step;
use super::{
    Kind, Lifetime, Place, SafePlaces,
    answers::{Decided, answers_in, look_at_the_clock},
    leftovers::is_in_a_file,
    old_note::OldNote,
};
use crate::{
    project_file::WorkMarks,
    session::project::copies::{Contents, FormerAnswer, Identity},
    terminal::say,
};
use document::file_lock::FileLock;
use std::{
    collections::BTreeSet,
    fs,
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
        // Билет — право говорить. Отвечать им нечего: кончились места — кончились и билеты.
        self.tour(
            beside,
            move |_| busy.clone(),
            move |place, _ticket| place.clears(|known| is_spare(&known.work)),
        );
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
                && let Err(error) = fs::remove_file(path)
            {
                say(format_args!("A spare answer about a copy stays: {error}"));
            }
        }
    }
}

impl Place {
    /// Прибирает за прошлыми запусками. `files` — файлы, в которых работа копий могла уже лежать.
    pub(super) fn tidies_up(&self, places: &SafePlaces, files: &BTreeSet<PathBuf>, rest: &Rest) {
        self.each_copy(sweep);
        self.each_copy(|copy| take_over(copy, places));
        self.clears(|known| {
            places.has_expired(&known.work) || is_in_lasting_file(known, places, files)
        });
        if self.kind != Kind::BesideProject {
            look_at_the_clock(&self.folder, self.now(), self.keeps_discarded);
        }
        let left = self.copies_left();
        if self.kind == Kind::BesideProject && left.as_ref().is_some_and(Vec::is_empty) {
            let is_empty = || self.copies_left().is_some_and(|left| left.is_empty());
            places.forgets_folder(&self.folder, is_empty);
        }
        if let Some(left) = rest.ends(left) {
            places.forgets_spare_answers(&left);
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
                Contents::Copy(known) => left.push(known.work),
                Contents::NotACopy => {}
                // Копия это или нет, скажет тот запуск, который её прочтёт.
                Contents::Unknown => return None,
            }
        }
        Some(left)
    }

    /// Убирает копии, которые `is_spare`. Открытую, поправленную и чужую на её месте не трогают.
    fn clears(&self, is_spare: impl Fn(&Identity) -> bool) {
        self.each_copy(|copy| {
            let Some(known) = Identity::of(copy).filter(&is_spare) else {
                return;
            };
            #[cfg(test)]
            let _ = self.disk.comes_to(Step::Sweep, copy);
            let Ok(_lock) = FileLock::take(copy) else {
                return;
            };
            // Пока шли к замку, на этом месте могло оказаться что угодно.
            let now = Identity::of(copy).filter(|now| now.work == known.work);
            let Some(now) = now.filter(&is_spare) else {
                return;
            };
            // О файле с той же работой диск отвечает не сразу, а замок останавливает только свои программы. Поэтому последним, когда ждать уже нечего, смотрят на саму копию.
            if Identity::of(copy).as_ref() != Some(&now) {
                return;
            }
            match fs::remove_file(copy) {
                Ok(()) => OldNote::forget(copy),
                Err(error) => say(format_args!("{} stays: {error}", copy.display())),
            }
        });
    }
}

/// Лежит ли вся работа копии в файле, который переживёт и перезагрузку.
fn is_in_lasting_file(known: &Identity, places: &SafePlaces, files: &BTreeSet<PathBuf>) -> bool {
    let Some(mark) = known.work.own() else {
        return false;
    };
    let files = known.former.iter().chain(files);
    let lasts = {
        let places = places.clone();
        move |file: &Path| places.lifetime_of(file) == Lifetime::Lasting
    };
    is_in_a_file(
        files,
        mark,
        places.files_answer_within * WAITS_LONGER,
        lasts,
    )
}

/// Прежняя сборка записала отказ рядом с копией. Отсюда он живёт там же, где и остальные: иначе срок ему считать не от чего.
fn take_over(copy: &Path, places: &SafePlaces) {
    let known = Identity::of(copy);
    if let Some(known) = known.filter(|known| known.former_answer == Some(FormerAnswer::Discarded))
        && !places.is_answered(&known.work)
    {
        places.remembers(&known.work, Decided::Settled);
    }
}

/// Убирает то, что осталось от недописанной копии: пустой файл под её именем и записку, за которой ничего нет.
fn sweep(copy: &Path) {
    // `None` — здесь лежит работа, или не узнать, что лежит.
    let blank = || match fs::metadata(copy) {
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
        Some(true) => fs::remove_file(copy).is_ok(),
        Some(false) => true,
        None => false,
    };
    if is_gone {
        OldNote::forget(copy);
    }
}
