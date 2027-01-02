//! Очередь у файла: пишут его, убирают и читают по одному, а опоздавший снимок не ложится поверх более нового.
//!
//! Диск бывает и зависшим. Ждать его перестают, а поток с записью остаётся жив и просыпается когда угодно. Поэтому каждому снимку дают номер
//! в тот же миг, когда его берут, а очередь помнит, какой лёг в файл последним.
use super::tidying::Confirmed;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

/// Который это снимок с запуска программы. Ревизии работы для этого мало: взгляд окна в файл ложится, а её не двигает.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct SnapshotNumber(u64);

/// Что известно о файле.
#[derive(Debug, Default)]
struct Line {
    is_busy: bool,
    /// Самый новый снимок, который в нём лежит. `None` — своего там ещё не оставляли.
    latest: Option<SnapshotNumber>,
}

/// Очереди всех файлов. Записанный помнят до конца программы: проснуться прежняя запись может и через час.
#[derive(Debug, Default)]
pub(super) struct FileQueue {
    given: AtomicU64,
    lines: Mutex<BTreeMap<PathBuf, Line>>,
    freed: Condvar,
}

fn whole<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    // Под этим замком лишь переставляют готовое: упавший поток оставил после себя целое.
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FileQueue {
    /// Номер снимку. Зовут под тем же замком, под которым его берут: иначе у более нового номер вышел бы меньше.
    pub fn next_number(&self) -> SnapshotNumber {
        SnapshotNumber(self.given.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// Ждёт, пока файл освободят, и занимает его.
    pub fn take(&self, real: &Path) -> Turn<'_> {
        let is_busy =
            |lines: &mut BTreeMap<PathBuf, Line>| lines.get(real).is_some_and(|line| line.is_busy);
        let waited = self.freed.wait_while(whole(&self.lines), is_busy);
        self.occupy(waited.unwrap_or_else(PoisonError::into_inner), real)
    }

    /// Занимает файл, если его сейчас никто не пишет и не убирает. Ждать здесь нельзя: тот, кто пишет, может ждать зависшего диска.
    pub fn try_take(&self, real: &Path) -> Option<Turn<'_>> {
        let lines = whole(&self.lines);
        let is_free = !lines.get(real).is_some_and(|line| line.is_busy);
        is_free.then(|| self.occupy(lines, real))
    }

    fn occupy(&self, mut lines: MutexGuard<'_, BTreeMap<PathBuf, Line>>, real: &Path) -> Turn<'_> {
        lines.entry(real.to_owned()).or_default().is_busy = true;
        Turn {
            queue: self,
            path: real.to_owned(),
        }
    }
}

/// Файл занят нами. Отпустили — берётся следующий.
pub(super) struct Turn<'a> {
    queue: &'a FileQueue,
    path: PathBuf,
}

impl Turn<'_> {
    /// Лежит ли в файле снимок новее этого: тогда писать этот уже поздно.
    pub fn has_newer_than(&self, number: SnapshotNumber) -> bool {
        let lines = whole(&self.queue.lines);
        let latest = lines.get(&self.path).and_then(|line| line.latest);
        latest.is_some_and(|latest| latest > number)
    }

    /// Этот снимок в файле лежит.
    pub fn holds(&self, number: SnapshotNumber) {
        if let Some(line) = whole(&self.queue.lines).get_mut(&self.path) {
            line.latest = line.latest.max(Some(number));
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut lines = whole(&self.queue.lines);
        if let Some(line) = lines.get_mut(&self.path) {
            line.is_busy = false;
            if line.latest.is_none() {
                lines.remove(&self.path);
            }
        }
        drop(lines);
        self.queue.freed.notify_all();
    }
}

/// Самый новый снимок проекта, который лежит в надёжном месте, где бы оно ни было. Помнит его и тот, чью запись ждать перестали: проснётся она —
/// и второй копии, со старой работой, рядом уже не заведёт. Копия стоит указателя.
#[derive(Clone, Debug, Default)]
pub(super) struct NewestSafe(Arc<Mutex<Newest>>);

#[derive(Debug, Default)]
struct Newest {
    number: SnapshotNumber,
    /// Где он лежит. Номер помнят навсегда, а лежит ли он там до сих пор, знает только диск.
    place: Option<Confirmed>,
}

impl NewestSafe {
    /// Снимок лежит в надёжном месте. Ответ — первый ли он там такой: лежал уже он сам или более новый — `false`.
    pub fn reach(&self, number: SnapshotNumber, place: Confirmed) -> bool {
        let mut newest = whole(&self.0);
        let is_first = newest.number < number;
        if is_first {
            let place = Some(place);
            *newest = Newest { number, place };
        }
        is_first
    }

    pub fn place(&self) -> Option<Confirmed> {
        whole(&self.0).place.clone()
    }

    pub fn is_at(&self, number: SnapshotNumber) -> bool {
        whole(&self.0).number >= number
    }

    pub fn is_past(&self, number: SnapshotNumber) -> bool {
        whole(&self.0).number > number
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Номер помнят у каждого файла свой, и назад он не идёт. Файл, в котором ничего не оставили, не помнят вовсе.
    #[test]
    fn a_file_remembers_the_newest_snapshot_in_it() {
        let queue = FileQueue::default();
        let [early, late] = [queue.next_number(), queue.next_number()];
        let (film, other) = (Path::new("/film"), Path::new("/other"));
        {
            let turn = queue.take(film);
            assert!(!turn.has_newer_than(early));
            turn.holds(late);
            turn.holds(early);
        }
        let turn = queue.take(film);
        assert!(turn.has_newer_than(early) && !turn.has_newer_than(late));
        assert!(queue.try_take(film).is_none(), "занят");
        assert!(!queue.take(other).has_newer_than(early));
        drop(turn);
        assert!(queue.try_take(film).is_some());
        let known: Vec<_> = whole(&queue.lines).keys().cloned().collect();
        assert_eq!(known, [film]);
    }
}
