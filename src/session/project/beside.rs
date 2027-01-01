//! Место рядом с файлом проекта: чьё оно и на что ссылается сам проект.
//!
//! Кладут туда посчитанную физику службы, а хозяин папки — тот, кто держит право писать проект. Поэтому и отвечает за неё тот же, кто знает, где проект живёт.
use super::{
    home::{Everything, InFileNow, OwnPlace, ProjectHome, Rewritten},
    names::is_project_name,
    not_ours,
};
use crate::{
    engine::solids::folder_beside,
    model::project::Project,
    project_file::{FilePrint, NotStored, load_document},
    session::services::ahead::physics::{
        known::KnownPhysics,
        place::{Documents, Hold, Homestead, Neighbour},
    },
};
use kernel::{Host, WeakHost, Whole, reasons};
use protocol::{Refusal, RefusalCode, VariantId};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

/// Это место глазами служб физики.
pub struct Beside {
    home: ProjectHome,
    /// Порт живёт внутри сессии, поэтому держать её сам не может.
    host: OnceLock<WeakHost>,
}

impl Beside {
    pub fn of(home: ProjectHome) -> Arc<Self> {
        Arc::new(Self {
            home,
            host: OnceLock::new(),
        })
    }

    /// С этого мига службам видно работу проекта, а `known` слышит, куда он переезжает и когда его записали.
    pub fn serve(&self, host: &Host, known: &KnownPhysics) {
        let is_first = self.host.set(host.weak()).is_ok();
        debug_assert!(is_first, "сессия у места одна");
        self.home.is_followed_by(known.clone());
    }
}

impl Beside {
    /// Сверяет файл с тем, что оставили в нём мы, и чужую запись читает заново. Не прочлась — права нет: на что она ссылается, неизвестно.
    fn reread(&self, own: &OwnPlace) -> Result<(), Refusal> {
        let not_read = |why: &dyn std::fmt::Debug| {
            eprintln!("Записанный проект не прочитался: {why:?}");
            Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_READ)
        };
        let found = FilePrint::on_disk(own.file.real()).map_err(|error| not_read(&error))?;
        // Файла может и не быть: тогда нужно то, что помним мы.
        let Some(print) = found.filter(|found| Some(*found) != own.file.left()) else {
            self.home.is_rewritten(own, None);
            return Ok(());
        };
        if self.home.knows_rewritten(own, print) {
            return Ok(());
        }
        let loaded = load_document(&own.path).map_err(|error| not_read(&error))?;
        let by = Rewritten {
            print: loaded.print,
            whole: Whole {
                document: loaded.document,
                variants: loaded.variants,
            },
        };
        self.home.is_rewritten(own, Some(by));
        Ok(())
    }
}

fn variants_of(whole: Whole) -> impl Iterator<Item = (VariantId, Project)> {
    let grown = whole.variants.list.into_iter();
    let grown = grown.map(|own| (VariantId(own.id), own.document));
    std::iter::once((VariantId::MAIN, whole.document)).chain(grown)
}

fn name_of(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl Neighbour {
    fn read(name: String, whole: Whole) -> Self {
        let documents = variants_of(whole).map(|(_, document)| document);
        Self {
            name,
            documents: Some(documents.collect()),
            is_open_elsewhere: false,
        }
    }
}

/// Проекты, у которых папка с физикой та же самая, что и у нашего. Замков на них не берут: их только читают.
fn neighbours_of(own: &OwnPlace, home: &ProjectHome) -> Vec<Neighbour> {
    let ours = folder_beside(&own.path);
    let unread = |path: &Path| Neighbour {
        name: name_of(path),
        documents: None,
        is_open_elsewhere: false,
    };
    // У имени без папки она — нынешняя.
    let folder = own.path.parent().filter(|own| *own != Path::new(""));
    let folder = folder.unwrap_or_else(|| Path::new("."));
    let listed = std::fs::read_dir(folder).and_then(|entries| {
        let paths = entries.map(|entry| Ok(entry?.path()));
        paths.collect::<std::io::Result<Vec<_>>>()
    });
    let files = match listed {
        Ok(files) => files.into_iter(),
        Err(error) => {
            eprintln!("Папка проекта не прочиталась: {error}");
            return vec![unread(folder)];
        }
    };
    let others = files.filter(|path| {
        is_project_name(path) && folder_beside(path) == ours && !own.file.is_at(path)
    });
    let read = others.map(|path| {
        // Спрашивают раньше, чем читают: закроют его между делом — прочтётся уже сохранённое.
        let is_open_elsewhere = home.is_open_elsewhere(&path);
        let neighbour = match load_document(&path) {
            Ok(loaded) => {
                let whole = Whole {
                    document: loaded.document,
                    variants: loaded.variants,
                };
                Neighbour::read(name_of(&path), whole)
            }
            Err(error) => {
                eprintln!(
                    "Проект {} рядом с нашим не прочитался: {error:?}",
                    path.display()
                );
                unread(&path)
            }
        };
        Neighbour {
            is_open_elsewhere,
            ..neighbour
        }
    });
    read.collect()
}

impl Homestead for Beside {
    fn folder(&self) -> Option<PathBuf> {
        Some(folder_beside(&self.home.path()?))
    }

    fn hold(&self) -> Result<Hold, Refusal> {
        loop {
            let Some(own) = self.home.own_place() else {
                let refusal = Refusal::new(RefusalCode::Unavailable);
                return Err(refusal.because(reasons::PROJECT_NOT_NAMED));
            };
            let right = own.file.right().map_err(|why| refused(&why))?;
            // Пока замка ждали, в файл могло писать другое окно. Что нужно его записи, узнают раньше, чем получат право убирать.
            self.reread(&own)?;
            // Замок берут, ничего не держа: проект за это время могли сохранить в другом месте.
            let is_still_here = self.home.own_place().is_some_and(|now| now.is(&own));
            if is_still_here {
                let (folder, is_exclusive) = (folder_beside(&own.path), right.is_exclusive());
                return Ok(Hold::new(folder, own.turn, is_exclusive, right));
            }
        }
    }

    fn documents(&self) -> Option<Documents> {
        let host = self.host.get()?.upgrade()?;
        // Диск читают раньше, чем смотрят на сам проект: он медленный.
        let own = self.home.own_place();
        let neighbours = own.as_ref();
        let mut neighbours = neighbours.map_or_else(Vec::new, |own| neighbours_of(own, &self.home));
        let Everything { turn, in_file, now } = self.home.everything(&host);
        let in_file = match in_file {
            InFileNow::Nothing => None,
            InFileNow::Ours(whole) => Some(whole),
            InFileNow::Theirs(whole) => {
                // Ветки там называются так же, но работа в них чужая, и спрашивать о ней надо как о чужой.
                let name = own.map_or_else(String::new, |own| name_of(&own.path));
                neighbours.push(Neighbour::read(name, whole));
                None
            }
        };
        let variants = in_file.into_iter().chain([now]).flat_map(variants_of);
        Some(Documents {
            project: turn,
            variants: variants.collect(),
            past: host.undoable_work(),
            neighbours,
        })
    }

    fn has_arrived(&self, from: &Path) {
        self.home.brought_from(|file| folder_beside(file) == from);
    }
}

/// Права нет: файл держит другое окно, или диск не дал замка.
fn refused(why: &NotStored) -> Refusal {
    why.trouble().map_or_else(
        || Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_WRITTEN),
        not_ours,
    )
}
