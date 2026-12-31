//! Ролики, которые заменили, пока по ним считали.
//!
//! Посчитанное тогда наполовину о прежнем, и его выбросили. Просить человека начать заново незачем: файл другой — и дело другое. Но браться сразу нельзя: файл, который пишут
//! прямо сейчас, меняется без конца, и каждый заход кончался бы тем же. Поэтому ждут, пока два взгляда подряд не застанут его одинаковым. Смотрит на диск наблюдатель, в своём
//! потоке, и руку службы ожидание не держит.
use crate::{
    file_watch::{FileWatch, Standing},
    session::works::tools::Afresh,
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::Duration,
};

/// Память одной службы. Копия — та же самая.
#[derive(Clone, Default)]
pub(super) struct Replaced(Arc<Memory>);

#[derive(Default)]
struct Memory {
    /// Заводят его с первым таким роликом: обычно их не бывает вовсе.
    watch: OnceLock<Option<FileWatch>>,
    files: Mutex<BTreeSet<PathBuf>>,
    /// Кого звать, когда ролик успокоился.
    services: OnceLock<Afresh>,
}

/// Можно ли браться за то, что считают по ролику.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Rest {
    /// Посреди работы его не меняли.
    Untouched,
    /// Меняли, и он ещё не успокоился.
    Restless,
    /// Меняли, а теперь он стоит таким: это уже другое дело.
    Settled(String),
}

impl Rest {
    /// Чем ключ дела отличается от прежнего. `None` — браться рано.
    pub(super) fn mark(&self) -> Option<String> {
        match self {
            Self::Untouched => Some(String::new()),
            Self::Restless => None,
            Self::Settled(standing) => Some(format!("-{standing}")),
        }
    }
}

impl Replaced {
    fn files(&self) -> MutexGuard<'_, BTreeSet<PathBuf>> {
        // Под замком только список: паника соседа его не портит.
        self.0.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Кого звать, когда ролик успокоился.
    pub(super) fn wakes(&self, services: &Afresh) {
        self.0.services.get_or_init(|| services.clone());
    }

    /// Работа застала замену. Ответ — есть ли кому смотреть за роликом: некому — неудача так и остаётся неудачей.
    pub(super) fn note(&self, path: &Path, every: Duration) -> bool {
        let Some(watch) = self.watch() else {
            return false;
        };
        let mut files = self.files();
        files.insert(path.to_owned());
        watch.keep_restless(&files, every);
        true
    }

    /// Остальных больше не ждут: дела о них нет.
    pub(super) fn only<'a>(&self, needed: impl Iterator<Item = &'a Path>, every: Duration) {
        let mut files = self.files();
        if files.is_empty() {
            return;
        }
        let needed: BTreeSet<&Path> = needed.collect();
        files.retain(|path| needed.contains(path.as_path()));
        if let Some(Some(watch)) = self.0.watch.get() {
            watch.keep_restless(&files, every);
        }
    }

    pub(super) fn rest_of(&self, path: &Path) -> Rest {
        if !self.files().contains(path) {
            return Rest::Untouched;
        }
        let watch = self.0.watch.get().and_then(Option::as_ref);
        match watch.and_then(|watch| watch.settled(path)) {
            Some(standing @ Standing::Here(_)) => Rest::Settled(standing.written_out()),
            _ => Rest::Restless,
        }
    }

    fn watch(&self) -> Option<&FileWatch> {
        let start = || {
            // Слабая: наблюдателя держит сама память.
            let memory = Arc::downgrade(&self.0);
            let ring = move || {
                let memory = memory.upgrade();
                let services = memory.as_ref().and_then(|own| own.services.get());
                services.into_iter().for_each(Afresh::ask_again);
            };
            FileWatch::start(ring)
                .inspect_err(|error| eprintln!("За роликом смотреть некому: {error}"))
                .ok()
        };
        self.0.watch.get_or_init(start).as_ref()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::test_support::TempDir;
    use std::{
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
        time::Instant,
    };

    /// Ролик пишут без остановки: каким его ни застань, он уже другой, и за него не берутся. Перестали — берутся, и дело уже другое. Заменили ещё раз — снова другое.
    #[test]
    fn a_film_is_taken_only_when_it_rests() {
        let folder = TempDir::new("replaced");
        let film = folder.file("street.mp4");
        std::fs::write(&film, "video").unwrap();
        let replaced = Replaced::default();
        assert_eq!(replaced.rest_of(&film), Rest::Untouched);
        let (is_written, looks) = (
            Arc::new(AtomicBool::new(true)),
            Arc::<AtomicUsize>::default(),
        );
        let (writes, looked) = (Arc::clone(&is_written), Arc::clone(&looks));
        replaced.watch().unwrap().before_look(move |path| {
            let number = looked.fetch_add(1, Ordering::SeqCst);
            if writes.load(Ordering::SeqCst) {
                std::fs::write(path, "video".repeat(number + 2)).unwrap();
            }
        });
        let until = |what: &str, is_so: &dyn Fn() -> bool| {
            let deadline = Instant::now() + Duration::from_secs(60);
            while !is_so() {
                assert!(Instant::now() < deadline, "не дождались: {what}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        assert!(replaced.note(&film, Duration::from_millis(1)));
        until("взглядов", &|| {
            assert_eq!(replaced.rest_of(&film), Rest::Restless);
            looks.load(Ordering::SeqCst) > 20
        });
        is_written.store(false, Ordering::SeqCst);
        until("покоя", &|| {
            matches!(replaced.rest_of(&film), Rest::Settled(_))
        });
        let first = replaced.rest_of(&film);
        assert_ne!(first.mark(), Rest::Untouched.mark());
        std::fs::write(&film, "another").unwrap();
        until("другого ролика", &|| {
            let rest = replaced.rest_of(&film);
            matches!(rest, Rest::Settled(_)) && rest != first
        });
        // О ролике больше не спрашивают — забыли и о нём.
        replaced.only(std::iter::empty(), Duration::from_millis(1));
        assert_eq!(replaced.rest_of(&film), Rest::Untouched);
    }
}
