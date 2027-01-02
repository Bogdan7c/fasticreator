//! Единственное место, где дверь смотрит на папки программ. Папка может лежать на сетевом диске, который замолчал, и тогда
//! вопрос о ней не кончается никогда. Поэтому смотрят отдельным потоком и вне замков (`admission.rs`), а права складывают уже
//! по запомненным ответам диска, без него.
use super::roles;
use kernel::{Charter, Files, RealPath, Rights};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// Права коннектора, как их прочли при последней их перемене: всё, что про них показывает окно, берётся отсюда.
#[derive(Clone, Default)]
pub(super) struct CardRights {
    pub rights: Rights,
    /// Папки программы с настоящими путями, прочитанными тогда же. `None` — папку не прочесть.
    pub folders: Vec<(String, Option<RealPath>)>,
    /// Папки, которые не ответили вовремя: пока их нет, программе нельзя ничего.
    pub silent: BTreeSet<String>,
}

impl CardRights {
    /// Права по записи, с папками такими, какими их запомнили. Записанное не меняют — ядру отдают то из него, что действует
    /// ([`roles::acting`]). О папке, о которой диска ещё не спрашивали, отвечают «не прочесть»: она закрыта.
    pub fn from_known(known: &BTreeMap<String, Answers>, charter: &Charter) -> Self {
        let folders = folders_of(charter);
        let disk = Remembered(folders.iter().filter_map(|folder| known.get(folder)));
        let real = |folder: &String| {
            let path = RealPath::find(&disk, Path::new(folder));
            (folder.clone(), path.ok())
        };
        Self {
            folders: charter.folders.iter().flatten().map(real).collect(),
            rights: Rights::read_charter(&disk, roles::acting(charter.clone())),
            silent: BTreeSet::new(),
        }
    }

    /// Папки `silent` не ответили: прав нет, и все папки программы закрыты.
    pub fn unanswered(charter: &Charter, silent: &BTreeSet<String>) -> Self {
        let folders = charter.folders.iter().flatten();
        Self {
            rights: Rights::default(),
            folders: folders.map(|folder| (folder.clone(), None)).collect(),
            silent: silent.clone(),
        }
    }
}

/// Папки, о которых по этой записи спросит ядро: программы и действующих строк. Убранную, которую помнит только строка
/// «спрашивать», не читают: замолчав, она держала бы всех из-за того, что ни на что не влияет.
pub(super) fn folders_of(charter: &Charter) -> BTreeSet<String> {
    // Пустой список программы — открывать негде, и о папках строк спрашивать не о чем.
    if charter.folders.as_ref().is_some_and(Vec::is_empty) {
        return BTreeSet::new();
    }
    let acting = roles::acting(charter.clone());
    let grants = acting.own.iter().chain(&acting.role);
    let of_rows = grants.flat_map(|grant| &grant.scope.folders);
    let of_program = acting.folders.iter().flatten();
    of_program.chain(of_rows).cloned().collect()
}

/// Что диск ответил об одной папке: все вопросы, которые о ней задаёт разбор пути, и ответы на них.
#[derive(Clone, Debug, Default)]
pub(super) struct Answers {
    real: BTreeMap<PathBuf, Result<PathBuf, io::ErrorKind>>,
    links: BTreeMap<PathBuf, Result<bool, io::ErrorKind>>,
}

/// Спрашивает диск об одной папке. Зовут из своего потока: замолчавший диск отсюда не вернётся.
pub(super) fn ask(disk: &dyn Files, folder: &str) -> Answers {
    let asked = Asked {
        disk,
        answers: Mutex::default(),
    };
    // Настоящий путь или причину, по которой его нет, ядро получит из тех же ответов.
    let _path = RealPath::find(&asked, Path::new(folder));
    asked
        .answers
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Диск, который запоминает, что ответил.
struct Asked<'a> {
    disk: &'a dyn Files,
    answers: Mutex<Answers>,
}

impl Files for Asked<'_> {
    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        let answer = self.disk.real_path(path);
        let kept = answer.as_ref().map(Clone::clone).map_err(io::Error::kind);
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.real.insert(path.to_path_buf(), kept);
        answer
    }

    fn is_link(&self, path: &Path) -> io::Result<bool> {
        let answer = self.disk.is_link(path);
        let kept = answer
            .as_ref()
            .map(|is_link| *is_link)
            .map_err(io::Error::kind);
        let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
        answers.links.insert(path.to_path_buf(), kept);
        answer
    }
}

/// Запомненные ответы вместо диска. Чего не спрашивали, того прочесть нельзя.
struct Remembered<Known>(Known);

impl<'a, Known> Files for Remembered<Known>
where
    Known: Iterator<Item = &'a Answers> + Clone + Send + Sync,
{
    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        let answer = self.0.clone().find_map(|answers| answers.real.get(path));
        let answer = answer
            .cloned()
            .unwrap_or(Err(io::ErrorKind::PermissionDenied));
        answer.map_err(io::Error::from)
    }

    fn is_link(&self, path: &Path) -> io::Result<bool> {
        let answer = self.0.clone().find_map(|answers| answers.links.get(path));
        let answer = answer
            .copied()
            .unwrap_or(Err(io::ErrorKind::PermissionDenied));
        answer.map_err(io::Error::from)
    }
}
