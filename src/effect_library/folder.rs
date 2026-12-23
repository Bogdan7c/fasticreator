//! Поток, который следит за папкой эффектов и сообщает, что в ней изменилось.
//!
//! Папка обходится по времени, а не по событиям файловой системы: обход десятка папок ничего не
//! стоит и одинаково работает на сетевых дисках и со ссылками.
use super::{
    luts::{LutWatch, OwnLuts},
    reading,
};
use effect_catalog::Effect;
use media_engine::playback::Wake;
use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, SystemTime},
};

/// Размер и время правки каждого файла эффекта.
pub(super) type Stamp = BTreeMap<String, (u64, Option<SystemTime>)>;

/// Папка с эффектом: прочитанный эффект или причина, почему его нет.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Found {
    pub(crate) folder: String,
    pub(crate) path: PathBuf,
    pub(crate) effect: Result<Arc<Effect>, String>,
}

/// Всё, что лежит в папке эффектов, по алфавиту.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Snapshot {
    pub(crate) effects: Vec<Found>,
    pub(crate) luts: OwnLuts,
    pub(crate) unreadable: Option<String>,
}

pub(crate) struct EffectFolder {
    path: PathBuf,
    snapshots: Receiver<Snapshot>,
    /// Поток ждёт на другом конце и уходит, когда папка больше не нужна.
    _alive: Sender<()>,
}

impl EffectFolder {
    /// `wake` будит окно, когда в папке что-то изменилось.
    pub(crate) fn watch(path: PathBuf, every: Duration, wake: Wake) -> io::Result<Self> {
        let (alive, gone) = channel::<()>();
        let (changes, snapshots) = channel();
        let root = path.clone();
        std::thread::Builder::new()
            .name("effect-folder".into())
            .spawn(move || {
                let mut watcher = Watcher::new(root);
                loop {
                    if let Some(snapshot) = watcher.look() {
                        if changes.send(snapshot).is_err() {
                            return;
                        }
                        wake();
                    }
                    if gone.recv_timeout(every) == Err(RecvTimeoutError::Disconnected) {
                        return;
                    }
                }
            })?;
        Ok(Self {
            path,
            snapshots,
            _alive: alive,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Последнее известное содержимое. `None` — с прошлого раза ничего не изменилось.
    pub(crate) fn news(&self) -> Option<Snapshot> {
        self.snapshots.try_iter().last()
    }
}

/// Папка эффекта между обходами.
struct Watched {
    /// Приметы при прошлом обходе.
    seen: Stamp,
    /// Приметы, при которых папку прочитали.
    read: Stamp,
    found: Found,
}

pub(super) struct Watcher {
    root: PathBuf,
    known: HashMap<String, Watched>,
    luts: LutWatch,
    told: Option<Snapshot>,
}

impl Watcher {
    pub(super) fn new(root: PathBuf) -> Self {
        Self {
            root,
            known: HashMap::new(),
            luts: LutWatch::new(),
            told: None,
        }
    }

    /// Обходит папку один раз. `None` — говорить не о чем.
    pub(super) fn look(&mut self) -> Option<Snapshot> {
        let snapshot = match folders(&self.root) {
            Ok(folders) => {
                let mut before = std::mem::take(&mut self.known);
                let mut effects = Vec::with_capacity(folders.len());
                for (name, path) in folders {
                    let Some(watched) = visit(&name, path, before.remove(&name)) else {
                        continue;
                    };
                    effects.push(watched.found.clone());
                    self.known.insert(name, watched);
                }
                Snapshot {
                    effects,
                    luts: self.luts.look(&self.root),
                    unreadable: None,
                }
            }
            Err(error) => Snapshot {
                effects: Vec::new(),
                luts: OwnLuts::default(),
                unreadable: Some(error.to_string()),
            },
        };
        let is_news = self.told.as_ref() != Some(&snapshot);
        is_news.then(|| {
            self.told = Some(snapshot.clone());
            snapshot
        })
    }
}

/// Папки внутри `root` по алфавиту. Самой `root` может ещё не быть: её создаёт первый эффект.
fn folders(root: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut folders = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // Скрытые папки — это служебное: `.git`, корзины, черновики редакторов.
        if !name.starts_with('.') && path.is_dir() {
            folders.push((name.into_owned(), path));
        }
    }
    folders.sort_unstable();
    Ok(folders)
}

/// Перечитывает папку, если её правили. `None` — эффекта в ней нет.
fn visit(name: &str, path: PathBuf, before: Option<Watched>) -> Option<Watched> {
    let stamp = match reading::stamp(&path) {
        Ok(stamp) if stamp.is_empty() => return None,
        Ok(stamp) => stamp,
        Err(error) => {
            return Some(Watched {
                seen: Stamp::new(),
                read: Stamp::new(),
                found: Found {
                    folder: name.to_owned(),
                    path,
                    effect: Err(format!("The folder cannot be read: {error}")),
                },
            });
        }
    };
    if let Some(mut watched) = before {
        // Файлы ещё пишутся: полупрочитанный эффект мигнул бы ложной ошибкой.
        let is_settled = watched.seen == stamp;
        if watched.read == stamp || !is_settled {
            watched.seen = stamp;
            return Some(watched);
        }
    }
    let effect = reading::read(&path, &stamp);
    Some(Watched {
        seen: stamp.clone(),
        read: stamp,
        found: Found {
            folder: name.to_owned(),
            path,
            effect,
        },
    })
}
