//! Замки, которые держит эта программа.
//!
//! Один и тот же файл она открывает и дважды: бросила читать и начала снова, ушла из проекта и тут же вернулась, читает копию, которую сама и
//! положила. Себе она не чужая, а система этого не знает и второго замка на том же файле не даст. Поэтому замок здесь один на файл и общий:
//! свободен он, когда его отпустил последний, и ждать для этого никого не надо.
use super::own_file::real_place;
use crate::file_lock::{FileLock, NoLock};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

/// Сколько раз переспросить, когда замок занят, а рядом его берёт наш же поток: занял, возможно, он и просто не успел об этом сказать.
/// Не настройка: между тем и другим нет ничего, кроме записи в память.
const ASKS: u32 = 50;
/// Столько раз из них переспрашивают о замке, который держит другая программа. Соседнее окно, когда ищет оставшиеся копии, берёт его на мгновение — узнать,
/// свободен ли. Поверить этому мгновению — открыть проект «занятым», хотя его никто не держит.
const ASKS_OTHERS: u32 = 10;
const ASKS_EVERY: Duration = Duration::from_millis(1);

/// Копия — о тех же замках.
#[derive(Clone, Debug, Default)]
pub struct Locks(Arc<Shared>);

#[derive(Debug, Default)]
struct Shared {
    files: Mutex<HashMap<PathBuf, Known>>,
    /// Файл, который убирали, убран или остался.
    has_left: Condvar,
}

#[derive(Debug, Default)]
struct Known {
    lock: Weak<FileLock>,
    /// Сколько потоков берут его прямо сейчас.
    takers: usize,
    /// Файл прямо сейчас убирают: кто хочет его занять, подождёт, чем это кончится.
    is_leaving: bool,
}

/// Чей это замок, если системе он кажется занятым.
enum Whose {
    Ours(Arc<FileLock>),
    /// Его берёт и другой наш поток.
    MaybeOurs,
    Theirs,
}

impl Locks {
    fn files(&self) -> MutexGuard<'_, HashMap<PathBuf, Known>> {
        // Под этим замком лишь переставляют готовое: упавший поток оставил после себя целое.
        self.0.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Занимает файл или присоединяется к тому, кто в этой же программе его уже держит. Диска ждёт без замка: зависший поток соседям не
    /// помеха.
    pub(super) fn take(&self, real: &Path) -> Result<Arc<FileLock>, NoLock> {
        let _taker = self.begin_taking(real);
        for asked in 1..=ASKS {
            if let Whose::Ours(lock) = self.whose(real)
                && lock.is_held()
            {
                return Ok(lock);
            }
            match FileLock::take(real) {
                Ok(lock) => return Ok(self.remember(real, lock)),
                Err(NoLock::Taken) => {}
                Err(why) => return Err(why),
            }
            match self.whose(real) {
                Whose::Ours(lock) => return Ok(lock),
                Whose::Theirs if asked >= ASKS_OTHERS => break,
                Whose::MaybeOurs | Whose::Theirs => std::thread::sleep(ASKS_EVERY),
            }
        }
        Err(NoLock::Taken)
    }

    /// Держит ли этот файл другая программа. Своя себе не чужая. Спрашивает диск.
    pub fn is_held_elsewhere(&self, path: &Path) -> bool {
        let real = real_place(path);
        matches!(self.whose(&real), Whose::Theirs) && FileLock::is_taken(&real)
    }

    fn whose(&self, real: &Path) -> Whose {
        let files = self.files();
        let Some(known) = files.get(real) else {
            return Whose::Theirs;
        };
        match known.lock.upgrade() {
            Some(lock) => Whose::Ours(lock),
            // Один из них — мы сами.
            None if known.takers > 1 => Whose::MaybeOurs,
            None => Whose::Theirs,
        }
    }

    fn remember(&self, real: &Path, lock: FileLock) -> Arc<FileLock> {
        let lock = Arc::new(lock);
        let mut files = self.files();
        files.entry(real.to_owned()).or_default().lock = Arc::downgrade(&lock);
        lock
    }

    fn begin_taking(&self, real: &Path) -> Taker<'_> {
        let is_leaving = |files: &mut HashMap<PathBuf, Known>| {
            files.get(real).is_some_and(|known| known.is_leaving)
        };
        let files = self.0.has_left.wait_while(self.files(), is_leaving);
        let mut files = files.unwrap_or_else(PoisonError::into_inner);
        files.entry(real.to_owned()).or_default().takers += 1;
        Taker {
            locks: self,
            real: real.to_owned(),
        }
    }

    /// Файл собрались убрать. `lock` — единственный, кто его держит, иначе убирать нельзя: `None`. Пока ответ жив, занять файл не выйдет ни у
    /// кого из своих.
    pub(super) fn begin_leaving(&self, real: &Path, lock: &Arc<FileLock>) -> Option<Leaving<'_>> {
        let mut files = self.files();
        let known = files.get_mut(real)?;
        let is_only_ours = known.takers == 0 && Arc::strong_count(lock) == 1;
        if !is_only_ours || known.is_leaving {
            return None;
        }
        known.is_leaving = true;
        Some(Leaving {
            locks: self,
            real: real.to_owned(),
        })
    }

    /// Дело с файлом кончено. Кто его ни держит, ни берёт, о том и не помнят.
    fn end(&self, real: &Path, change: impl FnOnce(&mut Known)) {
        let mut files = self.files();
        if let Some(known) = files.get_mut(real) {
            change(known);
            if known.takers == 0 && !known.is_leaving && known.lock.strong_count() == 0 {
                files.remove(real);
            }
        }
    }
}

/// Поток, который берёт замок.
struct Taker<'a> {
    locks: &'a Locks,
    real: PathBuf,
}

impl Drop for Taker<'_> {
    fn drop(&mut self) {
        self.locks.end(&self.real, |known| known.takers -= 1);
    }
}

/// Файл, который убирают.
pub(super) struct Leaving<'a> {
    locks: &'a Locks,
    real: PathBuf,
}

impl Drop for Leaving<'_> {
    fn drop(&mut self) {
        self.locks.end(&self.real, |known| known.is_leaving = false);
        self.locks.0.has_left.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    /// Двое своих держат один замок, чужому он не достаётся. Отпустил последний — и держать его больше некому.
    #[test]
    fn ones_own_lock_is_shared_and_strangers_wait() {
        let folder = TempDir::new("own-locks");
        // Занимают настоящий путь, как это делает файл проекта. Спрашивают другим его написанием: свой файл обязаны узнать и так.
        // Временная папка бывает не настоящей сама по себе: в Windows это короткое имя без `\\?\`, на macOS — ссылка.
        let film = real_place(&folder.file("film.fcreator"));
        let name = folder.path().file_name().unwrap();
        let spelled = folder.path().join("..").join(name).join("film.fcreator");
        let (ours, theirs) = (Locks::default(), Locks::default());
        let first = ours.take(&film).unwrap();
        let second = ours.take(&film).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(matches!(theirs.take(&film), Err(NoLock::Taken)));
        assert!(theirs.is_held_elsewhere(&spelled));
        assert!(!ours.is_held_elsewhere(&spelled), "свой замок — не чужой");
        drop(first);
        assert!(matches!(theirs.take(&film), Err(NoLock::Taken)));
        drop(second);
        assert!(!theirs.is_held_elsewhere(&film));
        assert!(folder.entries().is_empty(), "вопрос ничего не заводит");
        let elsewhere = theirs.take(&film).unwrap();
        assert!(ours.is_held_elsewhere(&film));
        assert!(matches!(ours.take(&film), Err(NoLock::Taken)));
        drop(elsewhere);
        assert!(ours.files().is_empty(), "о свободном не помнят");
    }

    /// Соседнее окно взяло замок на мгновение, чтобы узнать, свободен ли. Занятым файл от этого не считают.
    #[test]
    fn a_glance_of_a_stranger_is_not_taken_for_a_lock() {
        let folder = TempDir::new("own-locks-glance");
        let film = folder.file("film.fcreator");
        let (ours, theirs) = (Locks::default(), Locks::default());
        let waits_it_out = || {
            let glance = theirs.take(&film).unwrap();
            std::thread::scope(|scope| {
                scope.spawn(move || {
                    std::thread::sleep(Duration::from_millis(1));
                    drop(glance);
                });
                ours.take(&film).is_ok()
            })
        };
        // Занятая машина и мгновение растянет, но не всякий раз.
        assert!((0..5).any(|_| waits_it_out()));
    }

    /// Много своих потоков берут замок в один миг. Чужим он не покажется ни одному.
    #[test]
    fn threads_of_one_program_do_not_push_each_other_out() {
        let folder = TempDir::new("own-locks-together");
        let film = folder.file("film.fcreator");
        let locks = Locks::default();
        for round in 0..50 {
            let gate = std::sync::Barrier::new(4);
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    scope.spawn(|| {
                        gate.wait();
                        let taken = locks.take(&film);
                        assert!(taken.is_ok(), "круг {round}: {taken:?}");
                        gate.wait();
                    });
                }
            });
        }
    }

    /// Файл, который держит ещё кто-то из своих, убрать нельзя. А который убирают, до конца уборки никто не займёт.
    #[test]
    fn a_file_leaves_only_from_the_last_hands() {
        let folder = TempDir::new("own-locks-leaving");
        let film = folder.file("film.fcreator");
        let locks = Locks::default();
        let lock = locks.take(&film).unwrap();
        let reader = locks.take(&film).unwrap();
        assert!(locks.begin_leaving(&film, &lock).is_none());
        drop(reader);
        let leaving = locks.begin_leaving(&film, &lock).unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let locks = &locks;
            let film = &film;
            scope.spawn(move || {
                let taken = locks.take(film).is_ok();
                tell.send(taken).unwrap();
            });
            assert!(told.recv_timeout(Duration::from_millis(50)).is_err());
            drop(leaving);
            assert!(told.recv_timeout(Duration::from_secs(20)).unwrap());
        });
    }
}
