//! Новости диска: система сама говорит, что в папке что-то переменилось, и обходить её по часам незачем.
//!
//! Новость — только повод взглянуть. Что именно переменилось, решает взгляд того, чья это папка: события теряются, склеиваются и приходят посреди
//! записи, а на сетевом диске чужой правки не слышно вовсе. Поэтому без новостей тоже смотрят, но редко: сроки ведёт [`Looks`].
//!
//! Следят за папками, а не за самими файлами: программы заменяют файл целиком, и новость о прежнем была бы последней.
#[cfg(test)]
pub(crate) mod deaf;
mod looks;
#[cfg(test)]
mod tests;
mod volume;

pub(crate) use looks::{Found, LookPace, Looks};

use notify::{
    Config, Event, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _,
    event::ModifyKind,
};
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
        is_inside || self.is_on_the_way(changed)
    }

    /// Сама ли это вещь или папка по дороге к ней.
    fn is_on_the_way(&self, changed: &Path) -> bool {
        // Пути с общим началом стоят подряд, поэтому хватает первого не меньшего.
        let leads_to = |own: &BTreeSet<PathBuf>| {
            let mut next = own.range::<Path, _>((Bound::Included(changed), Bound::Unbounded));
            next.next().is_some_and(|own| own.starts_with(changed))
        };
        leads_to(&self.files) || leads_to(&self.folders)
    }

    /// Папки, о которых надо спросить систему. Нет самой — ближайшая над ней: там она и появится.
    fn standing(&self, mark_of: MarkOf) -> BTreeMap<PathBuf, FolderMark> {
        let homes = self.files.iter().filter_map(|file| file.parent());
        let folders = homes.chain(self.folders.iter().map(PathBuf::as_path));
        let once: BTreeSet<&Path> = folders.collect();
        let standing = once.into_iter().filter_map(|folder| {
            folder.ancestors().find_map(|own| {
                let facts = fs::metadata(own).ok().filter(fs::Metadata::is_dir)?;
                Some((own.to_owned(), mark_of(&facts)))
            })
        });
        standing.collect()
    }
}

type MarkOf = fn(&fs::Metadata) -> FolderMark;

/// Та ли это папка: под прежним именем могла встать другая, а новости остались бы у прежней. Одинаковы приметы бывают и у разных: номер удалённой папки
/// некоторые диски (ext4, XFS) тут же отдают новой. Поэтому о конце папки слушают ещё и саму систему: [`Told::ended`].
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

/// Чем кончилась подписка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Kept {
    pub heard: Heard,
    /// На какую-то папку подписались впервые или заново. Что в ней случилось до этого мига, новостью уже не станет: увидит это только взгляд после.
    pub is_renewed: bool,
}

/// Папка, о которой система рассказывает.
#[derive(Clone, Copy)]
struct Followed {
    mark: FolderMark,
    is_heard_whole: bool,
}

/// О чём с системой уже говорили.
#[derive(Default)]
struct Told {
    places: Places,
    ended: Ended,
}

/// Подписки, которым больше нельзя верить: папку убрали или унесли, и что стоит под её именем теперь, прежняя подписка не расскажет.
#[derive(Default)]
struct Ended {
    folders: BTreeSet<PathBuf>,
    /// Часть новостей потеряна, и какие именно, неизвестно.
    any: bool,
}

impl Ended {
    /// Убрали эту папку или ту, в которой она лежала.
    fn has(&self, folder: &Path) -> bool {
        self.any || folder.ancestors().any(|above| self.folders.contains(above))
    }
}

impl Told {
    /// Принимает новость. Ответ — надо ли о ней звонить.
    fn hear(&mut self, event: &notify::Result<Event>) -> bool {
        // Слушать стало трудно или часть новостей потеряна: что переменилось, неизвестно, и взглянуть надо самим.
        let Some(event) = event.as_ref().ok().filter(|event| !event.need_rescan()) else {
            self.ended.any = true;
            return true;
        };
        if may_end_a_folder(event.kind) {
            let ended = event.paths.iter();
            let ended = ended.filter(|path| self.places.is_on_the_way(path));
            self.ended.folders.extend(ended.cloned());
        }
        event.paths.iter().any(|path| self.places.is_about(path))
    }
}

/// Мог ли под этим именем встать уже другой: прежнего убрали, унесли, или появился новый.
const fn may_end_a_folder(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
    )
}

pub(crate) struct DiskNews {
    /// `None` — система рассказывать отказалась, и остаётся смотреть самим.
    watcher: Option<RecommendedWatcher>,
    told: Arc<Mutex<Told>>,
    followed: BTreeMap<PathBuf, Followed>,
    /// О беде уже сказали: каждый взгляд она повторялась бы.
    is_trouble_told: bool,
    mark_of: MarkOf,
}

/// Под замком только подменяют готовое: упавший поток оставил после себя целое.
fn lock(told: &Mutex<Told>) -> MutexGuard<'_, Told> {
    told.lock().unwrap_or_else(PoisonError::into_inner)
}

impl DiskNews {
    /// `ring` зовут из чужого потока, когда с одним из мест что-то случилось. Замок, который она берёт, нельзя держать, зовя [`keep`](Self::keep): тот
    /// ждёт этого же потока.
    pub fn start(ring: impl Fn() + Send + 'static) -> Self {
        let told = Arc::<Mutex<Told>>::default();
        let known = Arc::clone(&told);
        let hear = move |event: notify::Result<Event>| {
            #[cfg(test)]
            if event.as_ref().is_ok_and(deaf::is_unheard) {
                return;
            }
            let is_ours = lock(&known).hear(&event);
            if is_ours {
                ring();
            }
        };
        // Без чтений: иначе собственный взгляд был бы новостью и звал бы следующий.
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let mut news = Self {
            watcher: None,
            told,
            followed: BTreeMap::new(),
            is_trouble_told: false,
            mark_of: FolderMark::of,
        };
        match RecommendedWatcher::new(hear, config) {
            Ok(watcher) => news.watcher = Some(watcher),
            Err(error) => news.tell_trouble(&error),
        }
        news
    }

    /// Следит ровно за этим. Зовут перед каждым взглядом: папка могла появиться или смениться другой. Что случится после возврата, даст новость, а
    /// что случилось до него, увидит взгляд.
    pub fn keep(&mut self, places: Places) -> Kept {
        let Some(watcher) = &mut self.watcher else {
            return Kept {
                heard: Heard::NotAll,
                is_renewed: false,
            };
        };
        let standing = places.standing(self.mark_of);
        let ended = {
            let mut told = lock(&self.told);
            told.places = places;
            std::mem::take(&mut told.ended)
        };
        self.followed.retain(|folder, own| {
            let is_same = standing.get(folder) == Some(&own.mark) && !ended.has(folder);
            if !is_same {
                // Папку убрали — её подписка кончилась раньше нас, и отказ здесь ничего не значит.
                let _already_over = watcher.unwatch(folder);
            }
            is_same
        });
        let (mut trouble, mut is_renewed) = (None, false);
        for (folder, mark) in standing {
            if self.followed.contains_key(&folder) {
                continue;
            }
            match watcher.watch(&folder, RecursiveMode::NonRecursive) {
                Ok(()) => {
                    let is_heard_whole = volume::is_heard_whole(&folder);
                    let own = Followed {
                        mark,
                        is_heard_whole,
                    };
                    self.followed.insert(folder, own);
                    is_renewed = true;
                }
                Err(error) => trouble = Some(error),
            }
        }
        let is_heard_whole = self.followed.values().all(|own| own.is_heard_whole);
        let heard = if trouble.is_none() && is_heard_whole {
            Heard::Everything
        } else {
            Heard::NotAll
        };
        if let Some(error) = trouble {
            self.tell_trouble(&error);
        }
        Kept { heard, is_renewed }
    }

    fn tell_trouble(&mut self, error: &notify::Error) {
        if !std::mem::replace(&mut self.is_trouble_told, true) {
            eprintln!("О переменах на диске система не расскажет, смотреть будем сами: {error}");
        }
    }
}
