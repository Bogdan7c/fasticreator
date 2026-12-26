//! Поток шаблонов: следит за папкой и по просьбе пишет в неё.
//!
//! Папка обходится по времени, как и папка эффектов: это одинаково работает на сетевых дисках. Запись живёт
//! в том же потоке: пока шаблон пишется, читать его незачем.
use super::{
    PackError, REMOVED_FOLDER, ShelfPlaces, ShelvedTemplate, TemplateDraft, TemplateKey,
    TemplateProblem, free_place, is_template, opening, packing,
};
use crate::model::project::TemplateMark;
use lettering::Fonts;
use media_engine::playback::Wake;
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, SystemTime},
};

/// О чём просит окно.
#[derive(Debug)]
pub(crate) enum ShelfOrder {
    /// Сохранить графику. `ticket` вернётся с ответом.
    Save {
        ticket: u64,
        draft: Box<TemplateDraft>,
    },
    /// Положить на полку файл, который прислали.
    Import(PathBuf),
    Rename {
        path: PathBuf,
        name: String,
    },
    Remove(PathBuf),
}

#[derive(Debug)]
pub(crate) enum ShelfNews {
    /// Всё, что лежит в папке, по алфавиту.
    Content(Vec<ShelvedTemplate>),
    /// Папку не прочесть.
    Unreadable(String),
    Saved {
        ticket: u64,
        saved: Result<SavedTemplate, PackError>,
    },
    Imported {
        file: PathBuf,
        /// Имя, под которым шаблон встал на полку, или почему не встал.
        name: Result<String, TemplateProblem>,
    },
    /// Переименовать или убрать не вышло.
    Refused(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SavedTemplate {
    pub(crate) name: String,
    pub(crate) mark: TemplateMark,
    pub(crate) left_fonts: Vec<String>,
}

pub(crate) struct Shelf {
    places: ShelfPlaces,
    orders: Sender<ShelfOrder>,
    news: Receiver<ShelfNews>,
}

impl Shelf {
    /// `wake` будит окно, когда есть что рассказать.
    pub(crate) fn start(
        places: ShelfPlaces,
        fonts: Fonts,
        every: Duration,
        wake: Wake,
    ) -> io::Result<Self> {
        let (orders, tasks) = channel();
        let (told, news) = channel();
        let mut keeper = Keeper::new(places.clone(), fonts);
        std::thread::Builder::new()
            .name("templates".into())
            .spawn(move || {
                loop {
                    if let Some(one) = keeper.look() {
                        if told.send(one).is_err() {
                            return;
                        }
                        wake();
                    }
                    let order = match tasks.recv_timeout(every) {
                        Ok(order) => order,
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => return,
                    };
                    if let Some(answer) = keeper.fulfil(order) {
                        if told.send(answer).is_err() {
                            return;
                        }
                        wake();
                    }
                }
            })?;
        Ok(Self {
            places,
            orders,
            news,
        })
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.places.templates
    }

    /// `false` — поток остановился.
    pub(crate) fn ask(&self, order: ShelfOrder) -> bool {
        self.orders.send(order).is_ok()
    }

    pub(crate) fn news(&self) -> Option<ShelfNews> {
        self.news.try_recv().ok()
    }
}

/// Размер и время правки файла.
type Stamp = (u64, Option<SystemTime>);

struct Watched {
    /// Приметы при прошлом обходе.
    seen: Stamp,
    /// Приметы, при которых файл прочитали. `None` — ещё не читали.
    read: Option<Stamp>,
    shelved: Option<ShelvedTemplate>,
}

pub(super) struct Keeper {
    places: ShelfPlaces,
    fonts: Fonts,
    known: HashMap<PathBuf, Watched>,
    /// Что рассказали в прошлый раз: пути и приметы прочитанного.
    told: Option<Vec<(PathBuf, Option<Stamp>)>>,
    problem: Option<String>,
}

impl Keeper {
    pub(super) fn new(places: ShelfPlaces, fonts: Fonts) -> Self {
        Self {
            places,
            fonts,
            known: HashMap::new(),
            told: None,
            problem: None,
        }
    }

    /// Обходит папку один раз. Пусто — говорить не о чем.
    pub(super) fn look(&mut self) -> Option<ShelfNews> {
        let files = match files(&self.places.templates) {
            Ok(files) => files,
            Err(error) => {
                let problem = error.to_string();
                let is_known = self.problem.as_ref() == Some(&problem);
                self.problem = Some(problem.clone());
                return (!is_known).then_some(ShelfNews::Unreadable(problem));
            }
        };
        self.problem = None;
        let mut before = std::mem::take(&mut self.known);
        for (path, stamp) in files {
            let watched = self.visit(&path, stamp, before.remove(&path));
            self.known.insert(path, watched);
        }
        let mut now: Vec<_> = self
            .known
            .iter()
            .filter(|(_, watched)| watched.shelved.is_some())
            .map(|(path, watched)| (path.clone(), watched.read))
            .collect();
        now.sort_unstable();
        if self.told.as_ref() == Some(&now) {
            return None;
        }
        self.told = Some(now);
        let shelved = self.known.values().filter_map(|it| it.shelved.clone());
        let mut shelved: Vec<_> = shelved.collect();
        shelved.sort_by_cached_key(|it| (it.name.to_lowercase(), it.path.clone()));
        Some(ShelfNews::Content(shelved))
    }

    fn visit(&self, path: &Path, stamp: Stamp, before: Option<Watched>) -> Watched {
        let (seen, read, shelved) = before.map_or((None, None, None), |before| {
            (Some(before.seen), before.read, before.shelved)
        });
        // Файл ещё копируется: полупрочитанный шаблон мигнул бы ложной ошибкой.
        if read == Some(stamp) || seen != Some(stamp) {
            return Watched {
                seen: stamp,
                read,
                shelved,
            };
        }
        let content = opening::open(path, &self.places, &self.fonts).map(Arc::new);
        Watched {
            seen: stamp,
            read: Some(stamp),
            shelved: Some(ShelvedTemplate {
                key: TemplateKey::of(path),
                name: name_of(path),
                path: path.to_owned(),
                content,
            }),
        }
    }

    pub(super) fn fulfil(&mut self, order: ShelfOrder) -> Option<ShelfNews> {
        match order {
            ShelfOrder::Save { ticket, draft } => {
                let saved = packing::pack(*draft, &self.places, &self.fonts);
                Some(ShelfNews::Saved {
                    ticket,
                    saved: saved.map(|packed| {
                        self.trust(&packed.path);
                        SavedTemplate {
                            name: name_of(&packed.path),
                            mark: packed.mark,
                            left_fonts: packed.left_fonts,
                        }
                    }),
                })
            }
            ShelfOrder::Import(file) => {
                let name = self.import(&file);
                Some(ShelfNews::Imported { file, name })
            }
            ShelfOrder::Rename { path, name } => {
                let place = free_place(&self.places.templates, &name);
                let is_same = name_of(&path) == super::file_name(&name);
                let renamed = if is_same {
                    Ok(())
                } else {
                    fs::rename(&path, &place)
                };
                match renamed {
                    Ok(()) => {
                        self.trust(&place);
                        None
                    }
                    Err(error) => Some(ShelfNews::Refused(error.to_string())),
                }
            }
            ShelfOrder::Remove(path) => {
                let folder = self.places.templates.join(REMOVED_FOLDER);
                let moved = fs::create_dir_all(&folder)
                    .and_then(|()| fs::rename(&path, free_place(&folder, &name_of(&path))));
                moved
                    .err()
                    .map(|error| ShelfNews::Refused(error.to_string()))
            }
        }
    }

    /// Файл записан целиком нами самими: ждать, пока он перестанет меняться, незачем.
    fn trust(&mut self, path: &Path) {
        let Ok(stamp) = fs::metadata(path).map(|facts| stamp_of(&facts)) else {
            return;
        };
        let known = self.known.remove(path);
        let shelved = known.and_then(|known| known.shelved);
        self.known.insert(
            path.to_owned(),
            Watched {
                seen: stamp,
                read: None,
                shelved,
            },
        );
    }

    fn import(&mut self, file: &Path) -> Result<String, TemplateProblem> {
        // Непригодный файл на полку не кладут: о нём говорят сразу.
        let sent = opening::open(file, &self.places, &self.fonts)?;
        let mut shelved = self.known.values().filter_map(|it| it.shelved.as_ref());
        let same = shelved.find(|own| {
            let content = own.content.as_ref();
            content.is_ok_and(|content| content.mark == sent.mark)
        });
        if let Some(same) = same {
            return Ok(same.name.clone());
        }
        let place = free_place(&self.places.templates, &name_of(file));
        let copied = super::store::put_whole(&place, |target| {
            io::copy(&mut fs::File::open(file)?, target).map(drop)
        });
        copied.map_err(|error: io::Error| error.to_string())?;
        self.trust(&place);
        Ok(name_of(&place))
    }
}

fn name_of(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

fn stamp_of(facts: &fs::Metadata) -> Stamp {
    (facts.len(), facts.modified().ok())
}

/// Файлы шаблонов в самой папке. Папки ещё может не быть: её создаёт первый шаблон.
fn files(folder: &Path) -> io::Result<Vec<(PathBuf, Stamp)>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let is_hidden = name_of(&path).starts_with('.');
        // Файл мог исчезнуть между чтением папки и вопросом о нём.
        let facts = fs::metadata(&path).ok().filter(fs::Metadata::is_file);
        if let Some(facts) = facts.filter(|_| is_template(&path) && !is_hidden) {
            files.push((path, stamp_of(&facts)));
        }
    }
    Ok(files)
}
