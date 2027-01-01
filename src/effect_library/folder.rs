//! Что лежит в папке эффектов и что в ней изменилось с прошлого взгляда.
//!
//! Папка обходится по времени, а не по событиям файловой системы: обход десятка папок ничего не
//! стоит и одинаково работает на сетевых дисках и со ссылками. Когда смотреть, решает хозяин полок: [`crate::shelves`].
use super::{
    luts::{LutWatch, OwnLuts},
    reading,
};
use effect_catalog::{Effect, EffectTarget};
use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Instant, SystemTime},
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

impl Snapshot {
    /// Прочитанные эффекты, которым есть что рисовать.
    pub(crate) fn for_trial(&self) -> Vec<Arc<Effect>> {
        let effects = self.effects.iter();
        let effects = effects.filter_map(|found| found.effect.as_ref().ok());
        let drawn = effects.filter(|effect| effect.target() != EffectTarget::Sound);
        drawn.cloned().collect()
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

/// Папка эффектов между обходами.
pub(crate) struct EffectFolder {
    root: PathBuf,
    known: HashMap<String, Watched>,
    luts: LutWatch,
    told: Option<Snapshot>,
    is_restless: bool,
}

impl EffectFolder {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            known: HashMap::new(),
            luts: LutWatch::new(),
            told: None,
            is_restless: false,
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.root
    }

    /// Папки, которые обходит [`look`](Self::look): сама, папки эффектов и всё, где искали таблицы.
    pub(crate) fn folders(&self) -> impl Iterator<Item = &Path> {
        let effects = self
            .known
            .values()
            .map(|watched| watched.found.path.as_path());
        let own = std::iter::once(self.root.as_path());
        own.chain(effects).chain(self.luts.folders())
    }

    /// Застал ли прошлый взгляд новую папку эффекта или такую, в которой что-то сменилось: её могут ещё писать, и прочитанное — не последнее слово.
    pub(crate) const fn is_restless(&self) -> bool {
        self.is_restless
    }

    /// Когда таблицы обойдут снова. `None` — прошлый взгляд их не пропустил.
    pub(crate) fn next_walk_for_luts(&self) -> Option<Instant> {
        self.luts.next_walk()
    }

    /// То же, но и таблицы ищут заново, как бы недавно их ни искали: в папку только что положили.
    pub(crate) fn look_now(&mut self) -> Option<Snapshot> {
        self.luts.rest_is_over();
        self.look()
    }

    /// Обходит папку один раз. `None` — говорить не о чем.
    pub(crate) fn look(&mut self) -> Option<Snapshot> {
        self.is_restless = false;
        let snapshot = match folders(&self.root) {
            Ok(folders) => {
                let mut before = std::mem::take(&mut self.known);
                let mut effects = Vec::with_capacity(folders.len());
                for (name, path) in folders {
                    let before = before.remove(&name);
                    let former = before.as_ref().map(|before| before.seen.clone());
                    let Some(watched) = visit(&name, path, before) else {
                        continue;
                    };
                    self.is_restless |= former.as_ref() != Some(&watched.seen);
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
