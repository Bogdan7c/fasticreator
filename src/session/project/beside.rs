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
        place::{Documents, Evidence, Hold, Homestead, Neighbour, NoDocuments},
    },
};
use document::disk;
use document::{
    file_lock::{FileLock, NoLock},
    file_stamp::FileStamp,
};
use kernel::{Host, WeakHost, Whole, reasons};
use protocol::{Refusal, RefusalCode, VariantId};
use std::{
    io,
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

/// Папка, в которой лежит сам проект. У имени без папки она — нынешняя.
fn home_of(own: &OwnPlace) -> &Path {
    let folder = own.path.parent().filter(|own| *own != Path::new(""));
    folder.unwrap_or_else(|| Path::new("."))
}

/// Файлы проектов, у которых папка с физикой та же самая, что и у нашего.
fn neighbour_files(own: &OwnPlace) -> io::Result<Vec<PathBuf>> {
    let ours = folder_beside(&own.path);
    let files = disk::read_dir(home_of(own))?.map(|entry| Ok(entry?.path()));
    let mut files = files.collect::<io::Result<Vec<_>>>()?;
    files.retain(|path| {
        is_project_name(path) && folder_beside(path) == ours && !own.file.is_at(path)
    });
    files.sort();
    Ok(files)
}

/// Эти проекты. Замков на них не берут: их только читают.
fn neighbours_of(own: &OwnPlace, home: &ProjectHome) -> Vec<Neighbour> {
    let unread = |path: &Path| Neighbour {
        name: name_of(path),
        documents: None,
        is_open_elsewhere: false,
    };
    let others = match neighbour_files(own) {
        Ok(files) => files.into_iter(),
        Err(error) => {
            eprintln!("Папка проекта не прочиталась: {error}");
            return vec![unread(home_of(own))];
        }
    };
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

/// Занимает саму папку. Замок один на все окна и программы: закрепляют, переписывают, привозят и убирают только под ним, и новый файл соседа не попадёт под чужую уборку. Держат его недолго,
/// поэтому занятую папку стоит спросить ещё раз. `None` — замков на этом диске не бывает.
fn take_folder(folder: &Path) -> Result<Option<FileLock>, Refusal> {
    match FileLock::take(folder) {
        Ok(lock) => Ok(Some(lock)),
        Err(NoLock::Taken | NoLock::Unreadable) => {
            Err(Refusal::new(RefusalCode::Busy).because(reasons::PHYSICS_FOLDER_BUSY))
        }
        Err(NoLock::Unavailable(error)) => {
            eprintln!("Папку {} не запереть: {error}", folder.display());
            Ok(None)
        }
    }
}

impl Beside {
    /// Проект, пока он живёт рядом с папкой, на которую взяли право.
    fn place_of(&self, held: &Hold) -> Option<OwnPlace> {
        let own = self.home.own_place()?;
        (own.turn == held.project && folder_beside(&own.path) == held.folder).then_some(own)
    }

    /// По чему судят о файлах рядом: сама работа, файл проекта и соседи, открыт ли кто из них в другом окне.
    fn evidence(&self, host: &Host, own: &OwnPlace) -> Evidence {
        let look = |path: &Path| FileStamp::at(path).map(|own| own.written_out());
        let beside = neighbour_files(own).map(|files| {
            let looked = files.into_iter().map(|path| {
                let is_open = self.home.is_open_elsewhere(&path);
                (look(&path), path, is_open)
            });
            looked.collect::<Vec<_>>()
        });
        let beside = beside.map_err(|error| error.kind().to_string());
        let work = format!("{:?}", host.work_version());
        Evidence::of(&(work, look(own.file.real()), beside))
    }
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
            let folder = folder_beside(&own.path);
            let lock = take_folder(&folder)?;
            // Пока замка ждали, в файл могло писать другое окно. Что нужно его записи, узнают раньше, чем получат право убирать.
            self.reread(&own)?;
            // Замок берут, ничего не держа: проект за это время могли сохранить в другом месте.
            let is_still_here = self.home.own_place().is_some_and(|now| now.is(&own));
            if is_still_here {
                let is_exclusive = right.is_exclusive() && lock.is_some();
                return Ok(Hold::new(folder, own.turn, is_exclusive, (right, lock)));
            }
        }
    }

    fn documents(&self, held: &Hold) -> Result<Documents, NoDocuments> {
        let host = self.host.get().and_then(WeakHost::upgrade);
        let host = host.ok_or(NoDocuments::Gone)?;
        let own = self.place_of(held).ok_or(NoDocuments::Moved)?;
        // Раньше самих документов: поправят что-нибудь, пока читают, — приметы уже не сойдутся.
        let evidence = self.evidence(&host, &own);
        // Диск читают раньше, чем смотрят на сам проект: он медленный.
        let mut neighbours = neighbours_of(&own, &self.home);
        let everything = self.home.everything(&host, &own);
        let Everything { in_file, now } = everything.ok_or(NoDocuments::Moved)?;
        let in_file = match in_file {
            InFileNow::Nothing => None,
            InFileNow::Ours(whole) => Some(whole),
            InFileNow::Theirs(whole) => {
                // Ветки там называются так же, но работа в них чужая, и спрашивать о ней надо как о чужой.
                neighbours.push(Neighbour::read(name_of(&own.path), whole));
                None
            }
        };
        let variants = in_file.into_iter().chain([now]).flat_map(variants_of);
        Ok(Documents {
            variants: variants.collect(),
            past: host.undoable_work(),
            neighbours,
            evidence,
        })
    }

    fn is_as_seen(&self, held: &Hold, evidence: Evidence) -> bool {
        let host = self.host.get().and_then(WeakHost::upgrade);
        let now = host.zip(self.place_of(held));
        now.is_some_and(|(host, own)| self.evidence(&host, &own) == evidence)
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
