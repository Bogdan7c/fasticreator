//! Очередь у файла: пишут его, убирают и читают по одному, а опоздавший снимок не ложится поверх более нового.
//!
//! Диск бывает и зависшим. Ждать его перестают, а поток с записью остаётся жив и просыпается когда угодно. Поэтому каждому снимку дают номер в тот же миг, когда его берут, а очередь
//! помнит, какой лёг в файл последним и от каких уже отступились.
//!
//! Право заменить файл спрашивают последним, когда ждать больше нечего ([`Turn::may_replace`]). До этого мига от записи можно отступиться: место сразу достаётся следующей, а она сама,
//! когда проснётся, выбросит свой черновик. После него — уже нет: замену не остановить, и файл занят, пока диск не ответит.
use super::proof::Claim;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// Который это снимок с запуска программы. Ревизии работы для этого мало: взгляд окна в файл ложится, а её не двигает.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct SnapshotNumber(u64);

/// Что известно о файле.
#[derive(Debug, Default)]
struct Line {
    holder: Option<Holder>,
    /// Самый новый снимок, который в нём лежит. `None` — своего там ещё не оставляли.
    latest: Option<SnapshotNumber>,
}

/// Тот, кто занял файл.
#[derive(Debug)]
struct Holder {
    who: SnapshotNumber,
    step: Step,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Файл ещё прежний, и от дела можно отступиться.
    Prepares,
    /// Файл меняют прямо сейчас.
    Replaces,
}

/// Очереди всех файлов. Записанный помнят до конца программы: проснуться прежняя запись может и через час.
#[derive(Debug, Default)]
pub(super) struct FileQueue {
    given: AtomicU64,
    lines: Mutex<Lines>,
    freed: Condvar,
}

#[derive(Debug, Default)]
struct Lines {
    files: BTreeMap<PathBuf, Line>,
    /// Записи, которых больше не ждут.
    given_up: BTreeSet<SnapshotNumber>,
}

impl Lines {
    fn is_free(&self, real: &Path) -> bool {
        self.files
            .get(real)
            .is_none_or(|line| line.holder.is_none())
    }
}

/// Файл держат дольше срока: диск под ним не отвечает.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Silent;

fn whole<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    // Под этим замком лишь переставляют готовое: упавший поток оставил после себя целое.
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FileQueue {
    /// Номер снимку. Зовут под тем же замком, под которым его берут: иначе у более нового номер вышел бы меньше.
    pub fn next_number(&self) -> SnapshotNumber {
        SnapshotNumber(self.given.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// Ждёт, пока файл освободят, но не дольше `patience`, и занимает его.
    pub fn take(
        &self,
        real: &Path,
        who: SnapshotNumber,
        patience: Duration,
    ) -> Result<Turn<'_>, Silent> {
        let is_busy = |lines: &mut Lines| !lines.is_free(real);
        let waited = self
            .freed
            .wait_timeout_while(whole(&self.lines), patience, is_busy);
        let (lines, over) = waited.unwrap_or_else(PoisonError::into_inner);
        match over.timed_out() {
            true => Err(Silent),
            false => Ok(self.occupy(lines, real, who)),
        }
    }

    /// Занимает файл, если его сейчас никто не пишет и не убирает. Ждать здесь нельзя: тот, кто пишет, может ждать зависшего диска.
    pub fn try_take(&self, real: &Path) -> Option<Turn<'_>> {
        let who = self.next_number();
        let lines = whole(&self.lines);
        lines.is_free(real).then(|| self.occupy(lines, real, who))
    }

    fn occupy(
        &self,
        mut lines: MutexGuard<'_, Lines>,
        real: &Path,
        who: SnapshotNumber,
    ) -> Turn<'_> {
        let step = Step::Prepares;
        lines.files.entry(real.to_owned()).or_default().holder = Some(Holder { who, step });
        Turn {
            queue: self,
            path: real.to_owned(),
            who,
        }
    }

    /// Эту запись больше не ждут: файла она уже не тронет, а место её свободно. Застала её просьба посреди самой замены — место занято, пока диск не ответит.
    pub fn gives_up_on(&self, who: SnapshotNumber) {
        let mut lines = whole(&self.lines);
        lines.given_up.insert(who);
        for line in lines.files.values_mut() {
            let is_it = |holder: &mut Holder| holder.who == who && holder.step == Step::Prepares;
            drop(line.holder.take_if(is_it));
        }
        drop(lines);
        self.freed.notify_all();
    }

    pub fn has_given_up_on(&self, who: SnapshotNumber) -> bool {
        whole(&self.lines).given_up.contains(&who)
    }
}

/// Файл занят нами. Отпустили — берётся следующий.
pub(super) struct Turn<'a> {
    queue: &'a FileQueue,
    path: PathBuf,
    who: SnapshotNumber,
}

impl Turn<'_> {
    /// Лежит ли в файле снимок новее этого: тогда писать этот уже поздно.
    pub fn has_newer_than(&self, number: SnapshotNumber) -> bool {
        let lines = whole(&self.queue.lines);
        let latest = lines.files.get(&self.path).and_then(|line| line.latest);
        latest.is_some_and(|latest| latest > number)
    }

    /// Отступились ли от нас, пока мы ждали диска.
    pub fn is_given_up(&self) -> bool {
        self.queue.has_given_up_on(self.who)
    }

    /// Последний вопрос перед самой заменой: наша ли ещё очередь. «Да» отменить уже нельзя.
    pub fn may_replace(&self) -> bool {
        let mut lines = whole(&self.queue.lines);
        if lines.given_up.contains(&self.who) {
            return false;
        }
        let line = lines.files.get_mut(&self.path);
        let holder = line.and_then(|line| line.holder.as_mut());
        let Some(holder) = holder.filter(|holder| holder.who == self.who) else {
            return false;
        };
        holder.step = Step::Replaces;
        true
    }

    /// Этот снимок в файле лежит.
    pub fn holds(&self, number: SnapshotNumber) {
        if let Some(line) = whole(&self.queue.lines).files.get_mut(&self.path) {
            line.latest = line.latest.max(Some(number));
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut lines = whole(&self.queue.lines);
        if let Some(line) = lines.files.get_mut(&self.path) {
            // От нас могли уже отступиться, и тогда файл занял другой.
            drop(line.holder.take_if(|holder| holder.who == self.who));
            if line.latest.is_none() && line.holder.is_none() {
                lines.files.remove(&self.path);
            }
        }
        // Проснулась и кончилась: помнить о ней больше незачем.
        lines.given_up.remove(&self.who);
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
    place: Option<Claim>,
}

impl NewestSafe {
    /// Снимок лежит в надёжном месте. Ответ — первый ли он там такой: лежал уже он сам или более новый — `false`.
    pub fn reach(&self, number: SnapshotNumber, place: Claim) -> bool {
        let mut newest = whole(&self.0);
        let is_first = newest.number < number;
        if is_first {
            let place = Some(place);
            *newest = Newest { number, place };
        }
        is_first
    }

    pub fn place(&self) -> Option<Claim> {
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

    const AT_ONCE: Duration = Duration::ZERO;

    /// Номер помнят у каждого файла свой, и назад он не идёт. Файл, в котором ничего не оставили, не помнят вовсе.
    #[test]
    fn a_file_remembers_the_newest_snapshot_in_it() {
        let queue = FileQueue::default();
        let [early, late] = [queue.next_number(), queue.next_number()];
        let (film, other) = (Path::new("/film"), Path::new("/other"));
        {
            let turn = queue.take(film, early, AT_ONCE).unwrap();
            assert!(!turn.has_newer_than(early));
            turn.holds(late);
            turn.holds(early);
        }
        let turn = queue.take(film, late, AT_ONCE).unwrap();
        assert!(turn.has_newer_than(early) && !turn.has_newer_than(late));
        assert!(queue.try_take(film).is_none(), "занят");
        assert_eq!(queue.take(film, early, AT_ONCE).err(), Some(Silent));
        let elsewhere = queue.take(other, early, AT_ONCE).unwrap();
        assert!(!elsewhere.has_newer_than(early));
        drop((turn, elsewhere));
        assert!(queue.try_take(film).is_some());
        let known: Vec<_> = whole(&queue.lines).files.keys().cloned().collect();
        assert_eq!(known, [film]);
    }

    /// От записи отступились, пока она ждала диска: файл свободен, а сама она, проснувшись, его уже не тронет и чужой очереди не отпустит.
    #[test]
    fn a_write_that_was_given_up_replaces_nothing() {
        let queue = FileQueue::default();
        let film = Path::new("/film");
        let [hung, next] = [queue.next_number(), queue.next_number()];
        let sleeping = queue.take(film, hung, AT_ONCE).unwrap();
        queue.gives_up_on(hung);
        assert!(queue.has_given_up_on(hung) && !sleeping.may_replace());
        let turn = queue.take(film, next, AT_ONCE).unwrap();
        assert!(!sleeping.may_replace(), "очередь уже чужая");
        drop(sleeping);
        assert!(queue.try_take(film).is_none(), "отпустили чужую очередь");
        assert!(turn.may_replace());
        drop(turn);
        assert!(whole(&queue.lines).files.is_empty());
        assert!(whole(&queue.lines).given_up.is_empty());
    }

    /// Застали посреди самой замены: останавливать поздно, и файл занят, пока она не кончится.
    #[test]
    fn a_write_that_replaces_already_keeps_the_file() {
        let queue = FileQueue::default();
        let film = Path::new("/film");
        let [hung, next] = [queue.next_number(), queue.next_number()];
        let replacing = queue.take(film, hung, AT_ONCE).unwrap();
        assert!(replacing.may_replace());
        queue.gives_up_on(hung);
        assert_eq!(queue.take(film, next, AT_ONCE).err(), Some(Silent));
        drop(replacing);
        assert!(queue.take(film, next, AT_ONCE).is_ok());
    }
}
