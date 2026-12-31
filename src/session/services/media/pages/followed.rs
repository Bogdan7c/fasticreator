//! Файлы, за которыми идут вещи проекта, и почему какой-нибудь из них сейчас не читается.
//!
//! Помнит это одна память на программу. Пишут в неё службы ввоза и обновления, а читают окно, чужие программы и службы же, когда решают, не пора ли обновить. На диск
//! ходит только наблюдатель, в своём потоке.
use crate::{
    file_watch::{FileWatch, Unsettled},
    session::works::tools::Afresh,
};
use kernel::{Waker, reasons};
use protocol::{Refusal, RefusalCode};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::Duration,
};

/// Копия — та же самая память.
#[derive(Clone)]
pub struct Followed(Arc<Memory>);

struct Memory {
    /// Заводят его с первым файлом: у большинства проектов таких нет.
    watch: OnceLock<Option<FileWatch>>,
    /// Чьи файлы: у каждой службы свои.
    kept: Mutex<BTreeMap<&'static str, BTreeSet<PathBuf>>>,
    troubles: Mutex<BTreeMap<PathBuf, Refusal>>,
    /// Кого звать, когда файл сменился: службы решат, что с этим делать.
    services: Afresh,
    /// И окно: беда с файлом видна и там.
    window: OnceLock<Waker>,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Followed {
    pub fn new(services: Afresh) -> Self {
        Self(Arc::new(Memory {
            watch: OnceLock::new(),
            kept: Mutex::default(),
            troubles: Mutex::default(),
            services,
            window: OnceLock::new(),
        }))
    }

    /// Кому ещё рассказывать о переменах. Окно у программы одно.
    pub fn tells(&self, window: Waker) {
        let is_first = self.0.window.set(window).is_ok();
        debug_assert!(is_first, "окно у программы одно");
    }

    fn watch(&self) -> Option<&FileWatch> {
        let start = || {
            // Слабая: наблюдателя держит сама память.
            let memory = Arc::downgrade(&self.0);
            let ring = move || {
                if let Some(memory) = memory.upgrade() {
                    memory.ring();
                }
            };
            FileWatch::start(ring)
                .inspect_err(|error| eprintln!("За файлами проекта смотреть некому: {error}"))
                .ok()
        };
        self.0.watch.get_or_init(start).as_ref()
    }

    /// Следит за файлами этой службы и только за ними. Чужих она не трогает.
    pub(in crate::session::services::media) fn follow(
        &self,
        service: &'static str,
        paths: BTreeSet<PathBuf>,
        every: Duration,
    ) {
        let all: BTreeSet<PathBuf> = {
            let mut kept = lock(&self.0.kept);
            kept.insert(service, paths);
            kept.values().flatten().cloned().collect()
        };
        lock(&self.0.troubles).retain(|path, _| all.contains(path));
        if !all.is_empty() || self.0.watch.get().is_some() {
            let watch = self.watch();
            watch.iter().for_each(|watch| watch.keep(&all, every));
        }
    }

    /// Каким файл стоит, когда его никто не трогает: по этим словам видно, что он стал другим. `None` — на него ещё не смотрели.
    pub(super) fn standing(&self, path: &Path) -> Option<String> {
        let standing = self.0.watch.get()?.as_ref()?.settled(path)?;
        Some(standing.written_out())
    }

    /// Файл прочитали.
    pub(super) fn is_read(&self, path: &Path) {
        lock(&self.0.troubles).remove(path);
    }

    /// За файлом следят, а прочесть его не вышло. О том, за которым не следят, расскажет сам отказ работы.
    pub(super) fn is_in_trouble(&self, path: &Path, refusal: &Refusal) {
        let is_followed = lock(&self.0.kept).values().any(|own| own.contains(path));
        if is_followed {
            lock(&self.0.troubles).insert(path.to_owned(), refusal.clone());
        }
    }

    /// Почему с этим файлом беда. Отвечает по памяти.
    pub fn trouble(&self, path: &Path) -> Option<Refusal> {
        let watch = self.0.watch.get().and_then(Option::as_ref);
        let unsettled = watch.and_then(|watch| watch.unsettled(path));
        let unsettled = unsettled.map(|why| {
            let reason = match why {
                Unsettled::KeepsChanging => reasons::MEDIA_FILE_RESTLESS,
                Unsettled::DiskIsSilent => reasons::MEDIA_DISK_SILENT,
            };
            Refusal::new(RefusalCode::Failed).because(reason)
        });
        unsettled.or_else(|| lock(&self.0.troubles).get(path).cloned())
    }

    /// Смотрит на все файлы сейчас же.
    #[cfg(test)]
    pub fn look_now(&self) {
        let watch = self.0.watch.get().and_then(Option::as_ref);
        watch.iter().for_each(|watch| watch.look_now());
    }

    /// Каждый взгляд на диск начнётся с этого: так он зависает.
    #[cfg(test)]
    pub fn before_look(&self, deed: impl Fn(&Path) + Send + Sync + 'static) {
        self.watch().unwrap().before_look(deed);
    }
}

impl Memory {
    fn ring(&self) {
        self.services.ask_again();
        self.window.get().iter().for_each(|window| window.wake());
    }
}
