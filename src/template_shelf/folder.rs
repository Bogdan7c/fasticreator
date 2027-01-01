//! Папка шаблонов: что в ней лежит, что изменилось и как в неё кладут.
//!
//! Папка обходится по времени, как и папка эффектов: это одинаково работает на сетевых дисках. Когда смотреть и что писать, решает
//! хозяин полок: [`crate::shelves`]. Замок папки держит он же.
use super::{
    PackError, REMOVED_FOLDER, ShelfPlaces, ShelvedTemplate, Template, TemplateKey,
    TemplateProblem, free_place, opening,
    packing::{self, DraftPlace, TemplateDraft},
    place_of,
    store::{Draft, Over},
};
use crate::{
    atomic_file::settle,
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
    #[error("the name is taken")]
    Taken,
    /// Файл сменили у нас под рукой: в нём уже не то, что прочли.
    #[error("the file was just changed")]
    MovedOn,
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

    /// Застал ли прошлый взгляд шаблон, которого ещё не дописали: прочтут его, когда увидят таким же второй раз.
    pub(crate) fn is_restless(&self) -> bool {
        let mut known = self.known.values();
        known.any(|watched| watched.read != Some(watched.seen))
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

    /// Следующий обход прочтёт эти шаблоны сразу, не дожидаясь, пока файл успокоится: о них просят прямо сейчас.
    pub(crate) fn hurry(&mut self, places: &[String]) {
        for (path, watched) in &mut self.known {
            if places.contains(&place_of(path))
                && let Some(stamp) = FileStamp::at(path)
            {
                watched.seen = stamp;
            }
        }
    }

    /// В файле всё ещё то, что прочли. Смотрят на это вплотную к переезду.
    fn check(&self, path: &Path) -> Result<FileStamp, TemplateError> {
        let read = self.known.get(path).and_then(|known| known.read);
        let read = read.filter(|read| FileStamp::at(path) == Some(*read));
        read.ok_or(TemplateError::MovedOn)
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
        let folder = self.places.templates.clone();
        at_a_free_place(&folder, name, if_taken, |place| {
            self.pack(parcel.clone(), DraftPlace::New(place.to_owned()))
        })
    }

    /// Заменяет шаблон `path` новым изданием. Сменили его после последнего взгляда — он остаётся как есть.
    pub(crate) fn save_edition(
        &mut self,
        path: &Path,
        parcel: Project,
    ) -> Result<SavedTemplate, TemplateError> {
        let key = self.replaceable(path)?.mark.key;
        let place = DraftPlace::NewEdition {
            path: path.to_owned(),
            seen: self.check(path)?,
            key,
        };
        self.pack(parcel, place)
    }

    /// Шаблон, который можно заменить. Файла, который не прочёлся, не заменяют: что в нём, никто не знает.
    fn replaceable(&self, path: &Path) -> Result<Arc<Template>, TemplateError> {
        let known = self.known.get(path);
        let shelved = known.and_then(|known| known.shelved.as_ref());
        let content = shelved.and_then(|own| own.content.as_ref().ok());
        content.cloned().ok_or(TemplateError::Taken)
    }

    fn pack(&mut self, parcel: Project, place: DraftPlace) -> Result<SavedTemplate, TemplateError> {
        // Пока собирали, на новом месте появилось чужое, а прежнее издание сменили.
        let taken = match place {
            DraftPlace::New(_) => TemplateError::Taken,
            DraftPlace::NewEdition { .. } => TemplateError::MovedOn,
        };
        let draft = TemplateDraft { parcel, place };
        let packed = packing::pack(draft, &self.places, &self.fonts);
        let packed = packed.map_err(|error| match error {
            PackError::Disk(why) | PackError::Archive(template_file::WriteError::Disk(why))
                if why.kind() == io::ErrorKind::AlreadyExists =>
            {
                taken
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

    /// Кладёт на полку файл, который прислали. Такой уже лежит — отдаёт его место. `instead_of` — шаблон, который велели заменить.
    pub(crate) fn import(
        &mut self,
        file: &Path,
        instead_of: Option<&Path>,
        if_taken: IfTaken,
    ) -> Result<SavedTemplate, TemplateError> {
        // Присланное читают один раз, в черновик рядом с полкой. Проверяют и кладут уже его: сам файл облако может сменить в любой миг.
        let folder = self.places.templates.clone();
        let draft = Draft::write(&folder, |target| {
            let copied = opening::copy(file, &self.places, target)?;
            copied.map_err(TemplateError::WrongFile)
        })?;
        // Непригодный файл на полку не кладут: о нём говорят сразу.
        let sent = opening::open(draft.path(), &self.places, &self.fonts);
        let sent = sent.map_err(TemplateError::WrongFile)?;
        let shelved = self.shelved();
        let mut same = shelved.iter().filter(|own| {
            let content = own.content.as_ref();
            content.is_ok_and(|content| content.mark == sent.mark)
        });
        let path = match (instead_of, same.next()) {
            // Велели заменить один, а такой же лежит под другим именем: просили о названном.
            (Some(former), _) if self.replaceable(former)?.mark != sent.mark => {
                let seen = self.check(former)?;
                let settled = draft.settle(Over::Same(seen), former);
                settled.map_err(|error| match error.kind() {
                    io::ErrorKind::AlreadyExists => TemplateError::MovedOn,
                    _ => error.into(),
                })?;
                former.to_owned()
            }
            (Some(former), _) => former.to_owned(),
            (None, Some(same)) => same.path.clone(),
            (None, None) => at_a_free_place(&folder, &name_of(file), if_taken, |place| {
                draft.settle(Over::Nothing, place).map_err(taken)?;
                Ok(place.to_owned())
            })?,
        };
        self.trust(&path);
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
        let place = at_a_free_place(&self.places.templates, name, if_taken, |place| {
            self.move_to(path, place)
        })?;
        self.trust(&place);
        Ok(place)
    }

    /// Убирает файл в папку убранного: стереть его человек может и сам, а вернуть стёртый — нет. Отдаёт, куда убрали.
    pub(crate) fn remove(&mut self, path: &Path) -> Result<PathBuf, TemplateError> {
        let folder = self.places.templates.join(REMOVED_FOLDER);
        fs::create_dir_all(&folder)?;
        at_a_free_place(&folder, &name_of(path), IfTaken::AddNumber, |place| {
            self.move_to(path, place)
        })
    }

    /// Переносит файл, если в нём всё ещё то, что прочли, а место свободно.
    fn move_to(&self, path: &Path, place: &Path) -> Result<PathBuf, TemplateError> {
        self.check(path)?;
        let settled = settle(path, place).map_err(taken)?;
        match settled.draft_stays {
            None => Ok(place.to_owned()),
            Some(error) => undo_move(path, place, error),
        }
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

/// Прежнее имя `path` убрать не дали: файл не переехал, а раздвоился. Новое имя снимают, только если под прежним точно тот же файл, — иначе
/// оно может оказаться единственным, и лучше остаться обоим.
pub(super) fn undo_move(
    path: &Path,
    place: &Path,
    why: io::Error,
) -> Result<PathBuf, TemplateError> {
    let is_gone = |error: io::Error| error.kind() == io::ErrorKind::NotFound;
    if path.symlink_metadata().is_err_and(is_gone) {
        // Прежнее имя убрал кто-то другой: файл всё-таки переехал.
        return Ok(place.to_owned());
    }
    let was = FileStamp::at(path);
    // Номер файла среди примет есть только на Unix; без него одинаковое от того же самого не отличить.
    if cfg!(unix) && was.is_some() && was == FileStamp::at(place) {
        fs::remove_file(place)?;
    }
    Err(why.into())
}

fn taken(error: io::Error) -> TemplateError {
    match error.kind() {
        io::ErrorKind::AlreadyExists => TemplateError::Taken,
        _ => error.into(),
    }
}

/// Столько раз подряд место успевали занять. Не настройка: дальше это уже не случайность, а чужая работа.
const MOST_TRIES: usize = 8;

/// Делает `deed` на свободном месте. Заняли его, пока делали, — берут следующее, если номер разрешили.
fn at_a_free_place<Out>(
    folder: &Path,
    name: &str,
    if_taken: IfTaken,
    mut deed: impl FnMut(&Path) -> Result<Out, TemplateError>,
) -> Result<Out, TemplateError> {
    for _ in 0..MOST_TRIES {
        let place = free_place(folder, name, if_taken).ok_or(TemplateError::Taken)?;
        match deed(&place) {
            Err(TemplateError::Taken) if if_taken == IfTaken::AddNumber => {}
            done => return done,
        }
    }
    Err(TemplateError::Taken)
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
        if let Some(facts) = facts.filter(|_| template_file::is_template(&path) && !is_hidden) {
            files.push((path, FileStamp::of(&facts)));
        }
    }
    Ok(files)
}
