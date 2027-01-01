//! Новости диска: система сама говорит, что в папке что-то переменилось, и обходить её по часам незачем.
//!
//! Новость — только повод взглянуть. Что именно переменилось, решает взгляд того, чья это папка: события теряются, склеиваются и приходят посреди
//! записи, а на сетевом диске чужой правки не слышно вовсе. Поэтому без новостей тоже смотрят, но редко: сроки ведёт [`Looks`].
//!
//! Следят за папками, а не за самими файлами: программы заменяют файл целиком, и новость о прежнем была бы последней.
mod looks;
#[cfg(test)]
mod tests;

pub use looks::{LookPace, Looks};

use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    ops::Bound,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// За чем следить. Ничего из этого может ещё и не быть на диске.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Places {
    files: BTreeSet<PathBuf>,
    folders: BTreeSet<PathBuf>,
}

impl Places {
    /// Один файл. Ссылку правят через тот файл, на который она ведёт, поэтому следят и за ним.
    pub fn add_file(&mut self, file: &Path) {
        let is_link = fs::symlink_metadata(file).is_ok_and(|facts| facts.is_symlink());
        if is_link && let Ok(real) = fs::canonicalize(file) {
            self.files.insert(real);
        }
        self.files.insert(file.to_owned());
    }

    /// Всё, что лежит прямо в папке. Что глубже — отдельной просьбой.
    pub fn add_folder(&mut self, folder: &Path) {
        self.folders.insert(folder.to_owned());
    }

    /// Об этом ли новость: о самой вещи, о том, что в папке, или о папке по дороге к ним.
    fn is_about(&self, changed: &Path) -> bool {
        let is_inside = changed
            .parent()
            .is_some_and(|folder| self.folders.contains(folder));
        // Пути с общим началом стоят подряд, поэтому хватает первого не меньшего.
        let is_on_the_way = |own: &BTreeSet<PathBuf>| {
            let mut next = own.range::<Path, _>((Bound::Included(changed), Bound::Unbounded));
            next.next().is_some_and(|own| own.starts_with(changed))
        };
        is_inside || is_on_the_way(&self.files) || is_on_the_way(&self.folders)
    }

    /// Папки, о которых надо спросить систему. Нет самой — ближайшая над ней: там она и появится.
    fn standing(&self) -> BTreeMap<PathBuf, FolderMark> {
        let homes = self.files.iter().filter_map(|file| file.parent());
        let folders = homes.chain(self.folders.iter().map(PathBuf::as_path));
        let once: BTreeSet<&Path> = folders.collect();
        let standing = once.into_iter().filter_map(|folder| {
            folder.ancestors().find_map(|own| {
                let facts = fs::metadata(own).ok().filter(fs::Metadata::is_dir)?;
                Some((own.to_owned(), FolderMark::of(&facts)))
            })
        });
        standing.collect()
    }
}

/// Та ли это папка: под прежним именем могла встать другая, а новости остались бы у прежней.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FolderMark {
    #[cfg(unix)]
    place: (u64, u64),
    #[cfg(not(unix))]
    created: Option<std::time::SystemTime>,
}

impl FolderMark {
    fn of(facts: &fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Self {
            #[cfg(unix)]
            place: (facts.dev(), facts.ino()),
            #[cfg(not(unix))]
            created: facts.created().ok(),
        }
    }
}

/// Обо всём ли расскажет система.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Heard {
    Everything,
    /// О чём-то — нет: остаётся смотреть самим.
    NotAll,
}

pub(crate) struct DiskNews {
    /// `None` — система рассказывать отказалась, и остаётся смотреть самим.
    watcher: Option<RecommendedWatcher>,
    places: Arc<Mutex<Places>>,
    /// О каких папках система рассказывает.
    heard: BTreeMap<PathBuf, FolderMark>,
    /// О беде уже сказали: каждый взгляд она повторялась бы.
    is_trouble_told: bool,
}

/// Под замком только подменяют готовое: упавший поток оставил после себя целое.
fn lock(places: &Mutex<Places>) -> MutexGuard<'_, Places> {
    places.lock().unwrap_or_else(PoisonError::into_inner)
}

impl DiskNews {
    /// `ring` зовут из чужого потока, когда с одним из мест что-то случилось. Замок, который она берёт, нельзя держать, зовя [`keep`](Self::keep): тот
    /// ждёт этого же потока.
    pub fn start(ring: impl Fn() + Send + 'static) -> Self {
        let places = Arc::<Mutex<Places>>::default();
        let known = Arc::clone(&places);
        let hear = move |event: notify::Result<Event>| {
            // Часть событий потеряна или слушать стало трудно: что переменилось, неизвестно, и взглянуть надо самим.
            let is_ours = event.map_or(true, |event| {
                let places = lock(&known);
                event.need_rescan() || event.paths.iter().any(|path| places.is_about(path))
            });
            if is_ours {
                ring();
            }
        };
        // Без чтений: иначе собственный взгляд был бы новостью и звал бы следующий.
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let mut news = Self {
            watcher: None,
            places,
            heard: BTreeMap::new(),
            is_trouble_told: false,
        };
        match RecommendedWatcher::new(hear, config) {
            Ok(watcher) => news.watcher = Some(watcher),
            Err(error) => news.tell_trouble(&error),
        }
        news
    }

    /// Следит ровно за этим. Зовут перед каждым взглядом: папка могла появиться или смениться другой. Что случится после возврата, даст новость, а
    /// что случилось до него, увидит взгляд.
    pub fn keep(&mut self, places: Places) -> Heard {
        let Some(watcher) = &mut self.watcher else {
            return Heard::NotAll;
        };
        let standing = places.standing();
        *lock(&self.places) = places;
        self.heard.retain(|folder, mark| {
            let is_same = standing.get(folder) == Some(mark);
            if !is_same {
                // Папку убрали — её подписка кончилась раньше нас, и отказ здесь ничего не значит.
                let _already_over = watcher.unwatch(folder);
            }
            is_same
        });
        let mut trouble = None;
        for (folder, mark) in standing {
            if self.heard.contains_key(&folder) {
                continue;
            }
            match watcher.watch(&folder, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    self.heard.insert(folder, mark);
                }
                Err(error) => trouble = Some(error),
            }
        }
        match trouble {
            Some(error) => {
                self.tell_trouble(&error);
                Heard::NotAll
            }
            None => Heard::Everything,
        }
    }

    fn tell_trouble(&mut self, error: &notify::Error) {
        if !std::mem::replace(&mut self.is_trouble_told, true) {
            eprintln!(
                "О переменах на диске система не расскажет, смотреть будем изредка сами: {error}"
            );
        }
    }
}
