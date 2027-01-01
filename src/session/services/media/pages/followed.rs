//! Файлы, за которыми идут вещи проекта, и почему какой-нибудь из них сейчас не читается.
//!
//! Помнит это одна память на программу. Пишут в неё службы ввоза и обновления, а читают окно, чужие программы и службы же, когда решают, не пора ли обновить. На диск
//! ходит только наблюдатель, в своём потоке.
use crate::{
    file_watch::{FileWatch, Standing, Stood, Unsettled},
    session::works::tools::Afresh,
};
use kernel::{ProjectTurn, Waker, reasons};
use protocol::{Refusal, RefusalCode};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// Под этим именем за файлами следит окно, а не служба.
const ROW_PICTURES: &str = "row pictures";

/// Что известно о месте файла.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Whereabouts {
    /// На него ещё не смотрели, и скоро ответят.
    Unknown,
    Nowhere,
    /// Настоящий путь: человек мог назвать файл через ссылку, а проект знает его под настоящим. Ссылку переведут — станет другим и он.
    At(PathBuf),
}

/// Копия — та же самая память.
#[derive(Clone)]
pub struct Followed(Arc<Memory>);

struct Memory {
    /// Заводят его с первым файлом: у большинства проектов таких нет.
    watch: OnceLock<Option<FileWatch>>,
    /// Чьи файлы: у каждой службы свои.
    kept: Mutex<BTreeMap<&'static str, BTreeSet<PathBuf>>>,
    troubles: Mutex<BTreeMap<PathBuf, Refusal>>,
    /// О каком проекте эти неудачи.
    project: Mutex<Option<ProjectTurn>>,
    /// Кого звать, когда файл сменился: службы решат, что с этим делать.
    services: Afresh,
    /// И окно: беда с файлом видна и там.
    window: OnceLock<Waker>,
    /// Сколько раз наблюдатель замечал перемену.
    news: AtomicU64,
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
            project: Mutex::default(),
            services,
            window: OnceLock::new(),
            news: AtomicU64::new(0),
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

    /// Каким файл стоит, когда его никто не трогает. `None` — на него ещё не смотрели.
    fn stands(&self, path: &Path) -> Option<Standing> {
        self.0.watch.get()?.as_ref()?.settled(path)
    }

    /// Каким его застали впервые и каким он стоит теперь.
    pub(in crate::session::services::media) fn stood(&self, path: &Path) -> Option<Stood> {
        self.0.watch.get()?.as_ref()?.stood(path)
    }

    /// Каким он стоит, словами: по ним видно, что он стал другим.
    pub(super) fn standing(&self, path: &Path) -> Option<String> {
        self.stands(path).map(|standing| standing.written_out())
    }

    /// Файл прочитали.
    pub(super) fn is_read(&self, path: &Path) {
        lock(&self.0.troubles).remove(path);
    }

    /// Открыт этот проект: с чем не вышло в прежнем, прочитают заново.
    pub(in crate::session::services::media) fn opens(&self, project: ProjectTurn) {
        let mut known = lock(&self.0.project);
        if known.is_none_or(|own| own < project) {
            if known.is_some() {
                lock(&self.0.troubles).clear();
            }
            *known = Some(project);
        }
    }

    /// За файлом следят, а прочесть его не вышло. О том, за которым не следят, расскажет сам отказ работы. `project` — для которого читали: открыт уже другой —
    /// о нём эта неудача не говорит.
    pub(super) fn is_in_trouble(
        &self,
        project: Option<ProjectTurn>,
        path: &Path,
        refusal: &Refusal,
    ) {
        // Замок держат до конца: проект не сменят между вопросом и записью.
        let known = lock(&self.0.project);
        if known.zip(project).is_some_and(|(known, own)| own < known) {
            return;
        }
        let is_followed = lock(&self.0.kept).values().any(|own| own.contains(path));
        if is_followed {
            lock(&self.0.troubles).insert(path.to_owned(), refusal.clone());
        }
    }

    /// Окну нужны картинки строк: на месте ли они. Прежние просьбы окна этим кончаются.
    pub fn look_for(&self, files: &BTreeSet<PathBuf>, every: Duration) {
        let is_same = match lock(&self.0.kept).get(ROW_PICTURES) {
            Some(kept) => kept == files,
            None => files.is_empty(),
        };
        if !is_same {
            self.follow(ROW_PICTURES, files.clone(), every);
        }
    }

    /// Где файл лежит, судя по последнему взгляду. О молчащем диске не ждут: для него файла нет.
    pub fn whereabouts(&self, path: &Path) -> Whereabouts {
        let Some(watch) = self.0.watch.get() else {
            return Whereabouts::Unknown;
        };
        let Some(watch) = watch else {
            // Смотреть некому, и ответа не будет.
            return Whereabouts::Nowhere;
        };
        if watch.unsettled(path) == Some(Unsettled::DiskIsSilent) {
            return Whereabouts::Nowhere;
        }
        match watch.place(path) {
            None => Whereabouts::Unknown,
            Some((Standing::Here(_), real)) => {
                Whereabouts::At(real.unwrap_or_else(|| path.to_owned()))
            }
            Some(_) => Whereabouts::Nowhere,
        }
    }

    /// Стало другим — о каком-то файле известно новое.
    pub fn news(&self) -> u64 {
        self.0.news.load(Ordering::Acquire)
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
        self.news.fetch_add(1, Ordering::AcqRel);
        self.services.ask_again();
        self.window.get().iter().for_each(|window| window.wake());
    }
}
