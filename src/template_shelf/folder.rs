//! Папка шаблонов: что в ней лежит, что изменилось и как в неё кладут.
//!
//! Папка обходится по времени, как и папка эффектов: это одинаково работает на сетевых дисках. Когда смотреть и что писать, решает
//! хозяин полок: [`crate::shelves`]. Замок папки держит он же.
use super::{
    PackError, REMOVED_FOLDER, ShelfPlaces, ShelvedTemplate, TemplateKey, TemplateProblem,
    free_place, is_template, opening,
    packing::{self, DraftPlace, TemplateDraft},
    store::{self, Over},
};
use crate::{
    model::project::{Project, TemplateMark},
    personal_file::IfTaken,
};
use document::file_stamp::FileStamp;
use lettering::Fonts;
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Полка шаблонов одного взгляда.
#[derive(Debug, Clone, Default)]
pub(crate) struct TemplateShelf {
    /// Всё, что лежит в папке, по алфавиту.
    pub(crate) all: Vec<ShelvedTemplate>,
    /// Почему папку не прочесть.
    pub(crate) unreadable: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SavedTemplate {
    pub(crate) path: PathBuf,
    pub(crate) mark: TemplateMark,
    pub(crate) left_fonts: Vec<String>,
}

/// Почему папка прежняя.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TemplateError {
    #[error(transparent)]
    NotPacked(#[from] PackError),
    #[error("the file is not a template")]
    WrongFile(TemplateProblem),
    /// Имя занято, или файл сменили у нас под рукой.
    #[error("the name is taken")]
    Taken,
    #[error(transparent)]
    Disk(#[from] io::Error),
}

struct Watched {
    /// Приметы при прошлом обходе.
    seen: FileStamp,
    /// Приметы, при которых файл прочитали. `None` — ещё не читали.
    read: Option<FileStamp>,
    shelved: Option<ShelvedTemplate>,
}

pub(crate) struct TemplateFolder {
    places: ShelfPlaces,
    fonts: Fonts,
    known: HashMap<PathBuf, Watched>,
    /// Что рассказали в прошлый раз: пути и приметы прочитанного.
    told: Option<HashMap<PathBuf, Option<FileStamp>>>,
    problem: Option<String>,
}

impl TemplateFolder {
    pub(crate) fn new(places: ShelfPlaces, fonts: Fonts) -> Self {
        Self {
            places,
            fonts,
            known: HashMap::new(),
            told: None,
            problem: None,
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.places.templates
    }

    /// Обходит папку один раз. Пусто — говорить не о чем.
    pub(crate) fn look(&mut self) -> Option<TemplateShelf> {
        let files = match files(&self.places.templates) {
            Ok(files) => files,
            Err(error) => {
                let problem = error.to_string();
                let is_known = self.problem.as_ref() == Some(&problem);
                self.problem = Some(problem.clone());
                return (!is_known).then(|| TemplateShelf {
                    all: self.shelved(),
                    unreadable: Some(problem),
                });
            }
        };
        let was_unreadable = self.problem.take().is_some();
        let mut before = std::mem::take(&mut self.known);
        for (path, stamp) in files {
            let watched = self.visit(&path, stamp, before.remove(&path));
            self.known.insert(path, watched);
        }
        let known = self.known.iter();
        let known = known.filter(|(_, watched)| watched.shelved.is_some());
        let now = known.map(|(path, watched)| (path.clone(), watched.read));
        let now: HashMap<_, _> = now.collect();
        if self.told.as_ref() == Some(&now) && !was_unreadable {
            return None;
        }
        self.told = Some(now);
        Some(TemplateShelf {
            all: self.shelved(),
            unreadable: None,
        })
    }

    fn shelved(&self) -> Vec<ShelvedTemplate> {
        let shelved = self.known.values().filter_map(|it| it.shelved.clone());
        let mut shelved: Vec<_> = shelved.collect();
        shelved.sort_by_cached_key(|it| (it.name.to_lowercase(), it.path.clone()));
        shelved
    }

    fn visit(&self, path: &Path, stamp: FileStamp, before: Option<Watched>) -> Watched {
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

    /// Кладёт графику `parcel` новым шаблоном.
    pub(crate) fn save(
        &mut self,
        name: &str,
        parcel: Project,
        if_taken: IfTaken,
    ) -> Result<SavedTemplate, TemplateError> {
        let place = free_place(&self.places.templates, name, if_taken);
        self.pack(parcel, DraftPlace::New(place.ok_or(TemplateError::Taken)?))
    }

    /// Заменяет шаблон `path` новым изданием. Сменили его после последнего взгляда — он остаётся как есть.
    pub(crate) fn save_edition(
        &mut self,
        path: &Path,
        parcel: Project,
    ) -> Result<SavedTemplate, TemplateError> {
        let known = self.known.get(path).ok_or(TemplateError::Taken)?;
        let content = known.shelved.as_ref().map(|own| own.content.as_ref());
        // Файла, который не прочёлся, не заменяют: что в нём, никто не знает.
        let Some((Ok(template), seen)) = content.zip(known.read) else {
            return Err(TemplateError::Taken);
        };
        let place = DraftPlace::NewEdition {
            path: path.to_owned(),
            seen,
            key: template.mark.key,
        };
        self.pack(parcel, place)
    }

    fn pack(&mut self, parcel: Project, place: DraftPlace) -> Result<SavedTemplate, TemplateError> {
        let draft = TemplateDraft { parcel, place };
        let packed = packing::pack(draft, &self.places, &self.fonts);
        let packed = packed.map_err(|error| match error {
            // Пока собирали, на это место встало чужое.
            PackError::Disk(why) | PackError::Archive(template_file::WriteError::Disk(why))
                if why.kind() == io::ErrorKind::AlreadyExists =>
            {
                TemplateError::Taken
            }
            error => error.into(),
        })?;
        self.trust(&packed.path);
        Ok(SavedTemplate {
            path: packed.path,
            mark: packed.mark,
            left_fonts: packed.left_fonts,
        })
    }

    /// Кладёт на полку файл, который прислали. Такой уже лежит — отдаёт его место.
    pub(crate) fn import(
        &mut self,
        file: &Path,
        if_taken: IfTaken,
    ) -> Result<SavedTemplate, TemplateError> {
        // Непригодный файл на полку не кладут: о нём говорят сразу.
        let sent = opening::open(file, &self.places, &self.fonts);
        let sent = sent.map_err(TemplateError::WrongFile)?;
        let shelved = self.shelved();
        let same = shelved.iter().find(|own| {
            let content = own.content.as_ref();
            content.is_ok_and(|content| content.mark == sent.mark)
        });
        let path = match same {
            Some(same) => same.path.clone(),
            None => {
                let place = free_place(&self.places.templates, &name_of(file), if_taken);
                let place = place.ok_or(TemplateError::Taken)?;
                store::put_whole(&place, Over::Nothing, |target| {
                    io::copy(&mut fs::File::open(file)?, target).map(drop)
                })?;
                self.trust(&place);
                place
            }
        };
        Ok(SavedTemplate {
            path,
            mark: sent.mark,
            left_fonts: Vec::new(),
        })
    }

    /// Отдаёт новое место.
    pub(crate) fn rename(
        &mut self,
        path: &Path,
        name: &str,
        if_taken: IfTaken,
    ) -> Result<PathBuf, TemplateError> {
        if name_of(path) == super::file_name(name) {
            return Ok(path.to_owned());
        }
        let place = free_place(&self.places.templates, name, if_taken);
        let place = place.ok_or(TemplateError::Taken)?;
        fs::rename(path, &place)?;
        self.trust(&place);
        Ok(place)
    }

    /// Убирает файл в папку убранного: стереть его человек может и сам, а вернуть стёртый — нет. Отдаёт, куда убрали.
    pub(crate) fn remove(&mut self, path: &Path) -> Result<PathBuf, TemplateError> {
        let folder = self.places.templates.join(REMOVED_FOLDER);
        fs::create_dir_all(&folder)?;
        let place = free_place(&folder, &name_of(path), IfTaken::AddNumber);
        let place = place.ok_or(TemplateError::Taken)?;
        fs::rename(path, &place)?;
        Ok(place)
    }

    /// Файл записан целиком нами самими: ждать, пока он перестанет меняться, незачем.
    fn trust(&mut self, path: &Path) {
        let Some(stamp) = FileStamp::at(path) else {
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
}

fn name_of(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

/// Файлы шаблонов в самой папке. Папки ещё может не быть: её создаёт первый шаблон.
fn files(folder: &Path) -> io::Result<Vec<(PathBuf, FileStamp)>> {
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
            files.push((path, FileStamp::of(&facts)));
        }
    }
    Ok(files)
}
