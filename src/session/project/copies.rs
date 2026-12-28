//! Копии работы, которой не нашлось места в своём файле. Это обычные проекты, и открыть их можно без нас, из проводника.
//!
//! Рядом с копией лежит записка `.имя.note`: где проект жил и знает ли о копии человек. По записке копию и узнают, откуда бы её ни
//! открыли: своим файлом она не становится, а после первой удачной записи исчезает вместе с запиской.
//!
//! Мест несколько, и пробуют их по порядку: диск бывает полон, а папка — закрыта. Не вышло нигде — остаётся записка `.имя.lost` о том,
//! что пропало: следующий запуск её покажет.
use super::ProjectHome;
use crate::{
    model::project::Project,
    personal_home::Home,
    project_file::{
        AtomicProjectWriter, Consent, DEFAULT_FILE_NAME, FILE_EXTENSION, NotStored, OwnFile,
        ProjectRecord, WriteError,
    },
    terminal::say,
};
use document::file_lock::{FileLock, NoLock};
use kernel::Host;
use protocol::Revision;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

const FOLDER: &str = "Unsaved projects";
/// Чем кончаются имена записок.
const NOTE: &str = ".note";
const LOST: &str = ".lost";

/// Работа, которую пора сберечь.
#[derive(Debug, Clone)]
pub struct Work {
    pub document: Project,
    pub version: Revision,
    /// Имя проекта, каким его знает человек.
    name: String,
    /// Файл, в котором проект живёт или куда его собирались записать.
    former: Option<PathBuf>,
}

impl Work {
    /// Подтверждённое на этот миг.
    pub fn of(host: &Host, home: &ProjectHome) -> Self {
        // Версию узнают раньше документа: новая правка между ними попадёт в копию, а копию потом перепишут ещё раз.
        let version = host.revision();
        let former = home.lives_at();
        let named = former.as_deref().unwrap_or(Path::new(DEFAULT_FILE_NAME));
        Self {
            document: host.confirmed(),
            version,
            name: named
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            former,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn record(&self) -> ProjectRecord<'_> {
        // Личности у копии нет: она появится, когда копию откроют, и с прежним проектом её не спутают.
        ProjectRecord::of_project(&self.document, None)
    }
}

/// Почему копия не легла.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotKept {
    Disk(ErrorKind),
    File(WriteError),
    /// Диск не ответил вовремя.
    TooSlow,
    /// У пользователя нет ни одной папки, куда можно писать.
    NoPlace,
}

impl From<io::Error> for NotKept {
    fn from(error: io::Error) -> Self {
        Self::Disk(error.kind())
    }
}

/// Что записано рядом с копией.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Note {
    former: Option<PathBuf>,
    #[serde(default)]
    is_told: bool,
}

impl Note {
    /// `None` — записки нет: перед нами обычный проект.
    fn of(copy: &Path) -> Option<Self> {
        let bytes = fs::read(beside(copy, NOTE)).ok()?;
        // Записка испорчена — копия всё равно остаётся копией.
        Some(serde_json::from_slice(&bytes).unwrap_or_default())
    }

    fn write(&self, copy: &Path) -> io::Result<()> {
        let known = Self {
            // Имя, которого не записать текстом, подсказать потом не выйдет. Сама копия от этого не хуже.
            former: self.former.clone().filter(|path| path.to_str().is_some()),
            ..*self
        };
        let bytes = serde_json::to_vec(&known)?;
        document::atomic_file::replace(&beside(copy, NOTE), &bytes).map(drop)
    }
}

/// Имя соседнего файла: начинается с точки, и рядом с копией его не видно.
fn beside(copy: &Path, ending: &str) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(copy.file_name().unwrap_or_default());
    name.push(ending);
    copy.with_file_name(name)
}

/// Копия, которую мы оставили или открыли проектом.
#[derive(Debug, Clone)]
pub struct KeptCopy {
    path: PathBuf,
    file: Arc<OwnFile>,
    former: Option<PathBuf>,
}

impl KeptCopy {
    /// `None` — по этому пути лежит обычный проект.
    pub(super) fn at(path: &Path, file: &Arc<OwnFile>) -> Option<Self> {
        Note::of(path).map(|note| Self {
            path: path.to_owned(),
            file: file.clone(),
            former: note.former,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Файл, в котором проект жил.
    pub fn former(&self) -> Option<&Path> {
        self.former.as_deref()
    }

    pub(super) const fn file(&self) -> &Arc<OwnFile> {
        &self.file
    }

    /// Пишет поверх прежней записи — своей: копию могли открыть и поправить, и тогда она уже не наша.
    pub fn renew(&self, work: &Work) -> Result<(), NotKept> {
        let saved = self
            .file
            .save(work.record(), Consent::OwnWork, &AtomicProjectWriter::new());
        saved.map_err(not_kept)?;
        self.tell(false);
        Ok(())
    }

    /// Вся работа легла в свой файл. Копию убирают, если в ней то самое, что мы оставили, и никто её не открыл.
    pub fn is_not_needed(&self) {
        if self.file.remove() {
            self.forget_note();
        }
    }

    /// Проект записали прямо сюда: теперь это его файл, а не копия.
    pub(super) fn is_a_project_now(&self) {
        self.forget_note();
    }

    /// С проектом расстались, а сама копия остаётся человеку. Спрашивать о ней больше не станут.
    pub fn leave(&self) {
        self.tell(true);
        self.file.let_go();
    }

    pub fn let_go(&self) {
        self.file.let_go();
    }

    fn tell(&self, is_told: bool) {
        let note = Note {
            former: self.former.clone(),
            is_told,
        };
        // Копия цела и без записки. Но при запуске о ней тогда не скажут.
        if let Err(error) = note.write(&self.path) {
            say(format_args!(
                "The note about {} was not written: {error}",
                self.path.display()
            ));
        }
    }

    fn forget_note(&self) {
        // Не убралась — не беда: без копии она ничего не значит.
        let _ = fs::remove_file(beside(&self.path, NOTE));
    }
}

fn not_kept(why: NotStored) -> NotKept {
    match why {
        NotStored::File(error) => NotKept::File(error),
        NotStored::OpenElsewhere | NotStored::LockUnreadable | NotStored::Counter(_) => {
            NotKept::Disk(ErrorKind::ResourceBusy)
        }
    }
}

/// Одно место для копий.
#[derive(Debug, Clone)]
pub struct Place {
    folder: PathBuf,
    kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Личная папка программы.
    Own,
    /// Папка самого проекта. Копию там называют копией: рядом лежит проект с тем же именем.
    BesideProject,
    /// Временная папка системы. Она общая, поэтому свою в ней закрывают от чужих и чужой не доверяют.
    Temporary,
}

impl Place {
    /// Кладёт копию под именем проекта. Прежних копий не затирает: занято — рядом встаёт «имя 2».
    pub fn keep(&self, work: &Work) -> Result<KeptCopy, NotKept> {
        self.prepare()?;
        let name = match self.kind {
            Kind::BesideProject => format!("{} (unsaved copy)", work.name),
            Kind::Own | Kind::Temporary => work.name.clone(),
        };
        let path = self.free_place(&name)?;
        let copy = KeptCopy {
            file: Arc::new(OwnFile::at(&path)),
            path,
            former: work.former.clone(),
        };
        // Место мы только что заняли сами.
        let saved = copy.file.save(
            work.record(),
            Consent::Anything,
            &AtomicProjectWriter::new(),
        );
        if let Err(why) = saved {
            // Пустого файла под именем проекта не оставляют. Главная причина уже есть.
            let _ = fs::remove_file(&copy.path);
            return Err(not_kept(why));
        }
        copy.tell(false);
        // Держать копию незачем: открыть её может кто угодно.
        copy.let_go();
        Ok(copy)
    }

    /// Занимает свободное имя. Файл заводят сразу: два окна, которые система закрывает в один миг, выбрали бы одно и то же.
    fn free_place(&self, name: &str) -> Result<PathBuf, NotKept> {
        for number in 1_u32.. {
            let name = match number {
                1 => format!("{name}.{FILE_EXTENSION}"),
                number => format!("{name} {number}.{FILE_EXTENSION}"),
            };
            let place = self.folder.join(name);
            match File::create_new(&place) {
                Ok(_) => return Ok(place),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err(NotKept::NoPlace)
    }

    fn prepare(&self) -> io::Result<()> {
        match self.kind {
            Kind::BesideProject => Ok(()),
            Kind::Own => fs::create_dir_all(&self.folder),
            Kind::Temporary => {
                if let Some(ours) = self.folder.parent() {
                    make_private(ours)?;
                }
                fs::create_dir_all(&self.folder)
            }
        }
    }

    /// Можно ли верить тому, что здесь лежит.
    fn is_trusted(&self) -> bool {
        let ours = self.folder.parent();
        self.kind != Kind::Temporary || ours.is_some_and(|ours| is_private(ours).unwrap_or(false))
    }

    /// Файлы с этим окончанием: о ком записка и она сама.
    fn notes(&self, ending: &str) -> Vec<(String, PathBuf)> {
        let entries = self.is_trusted().then(|| fs::read_dir(&self.folder).ok());
        let entries = entries.flatten().into_iter().flatten();
        let notes = entries.filter_map(|entry| {
            let name = entry.ok()?.file_name();
            let about = name.to_str()?.strip_prefix('.')?.strip_suffix(ending)?;
            Some((about.to_owned(), self.folder.join(&name)))
        });
        notes.collect()
    }

    fn untold(&self) -> impl Iterator<Item = (SystemTime, PathBuf)> {
        let copies = self.notes(NOTE).into_iter();
        copies.filter_map(|(name, _)| {
            let copy = self.folder.join(name);
            // Копию могли и убрать. А та, что открыта в соседнем окне, уже нашла человека.
            let written_at = fs::metadata(&copy).ok()?.modified().ok()?;
            let is_news = !Note::of(&copy)?.is_told && !is_open(&copy);
            is_news.then_some((written_at, copy))
        })
    }
}

fn is_open(copy: &Path) -> bool {
    matches!(FileLock::take(copy), Err(NoLock::Taken))
}

/// Заводит папку, в которую чужим хода нет.
fn make_private(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    match builder.create(folder) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
        Ok(()) | Err(_) => {}
    }
    match is_private(folder)? {
        true => Ok(()),
        false => Err(ErrorKind::PermissionDenied.into()),
    }
}

/// Наша ли это папка. В общей под нашим именем её мог завести и чужой.
#[cfg(unix)]
fn is_private(folder: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    // Ссылке не верят: ведёт она куда угодно.
    let known = folder.symlink_metadata()?;
    let is_ours = known.uid() == rustix::process::getuid().as_raw();
    Ok(known.is_dir() && is_ours && known.mode() & 0o077 == 0)
}

/// Здесь временная папка у каждого пользователя своя.
#[cfg(not(unix))]
fn is_private(folder: &Path) -> io::Result<bool> {
    Ok(folder.symlink_metadata()?.is_dir())
}

/// Работа, которую не удалось записать нигде.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lost {
    pub project: String,
    /// Причина словами для человека.
    pub why: String,
}

/// Куда класть работу, которой нет места в своём файле. По умолчанию — никуда: так живут проверки.
#[derive(Debug, Clone, Default)]
pub struct SafePlaces {
    own: Option<PathBuf>,
    temporary: Vec<PathBuf>,
}

impl SafePlaces {
    /// Места нынешнего пользователя.
    pub fn usual() -> Self {
        // Обычную временную папку система чистит при выключении, а гасят компьютер как раз тогда, когда копия и нужна. Поэтому
        // сперва пробуют ту, что перезапуск переживает.
        #[cfg(unix)]
        let shared = [PathBuf::from("/var/tmp"), std::env::temp_dir()];
        #[cfg(not(unix))]
        let shared = [std::env::temp_dir()];
        let own = Home::Own.folder();
        Self::of(own, shared)
    }

    /// `own` — личная папка программы, `shared` — временные папки, общие для всех пользователей.
    pub fn of(own: Option<PathBuf>, shared: impl IntoIterator<Item = PathBuf>) -> Self {
        #[cfg(unix)]
        let name = format!("fasticreator-{}", rustix::process::getuid().as_raw());
        #[cfg(not(unix))]
        let name = "fasticreator";
        let mut temporary: Vec<_> = shared
            .into_iter()
            .map(|folder| folder.join(&name))
            .collect();
        temporary.dedup();
        Self { own, temporary }
    }

    /// Личная папка и ничего больше.
    #[cfg(test)]
    pub fn within(own: &Path) -> Self {
        Self::of(Some(own.to_owned()), [])
    }

    /// Места, о которых знают без всякого проекта.
    fn known(&self) -> impl Iterator<Item = Place> {
        let place = |folder: &PathBuf, kind| Place {
            folder: folder.join(FOLDER),
            kind,
        };
        let own = self.own.iter().map(move |own| place(own, Kind::Own));
        let temporary = self.temporary.iter();
        own.chain(temporary.map(move |folder| place(folder, Kind::Temporary)))
    }

    /// Куда пробовать класть эту работу, по порядку: личная папка, рядом с самим проектом, временная папка системы.
    pub fn in_order(&self, work: &Work) -> Vec<Place> {
        let mut places: Vec<_> = self.known().collect();
        let project = work.former.as_deref().and_then(Path::parent);
        if let Some(folder) = project {
            let at = places
                .iter()
                .filter(|place| place.kind == Kind::Own)
                .count();
            let folder = folder.to_owned();
            let kind = Kind::BesideProject;
            places.insert(at, Place { folder, kind });
        }
        places
    }

    /// Кладёт копию туда, где получится. Ошибка — первая: дальше пробовали уже запасные места.
    pub fn keep(&self, work: &Work) -> Result<KeptCopy, NotKept> {
        let mut first = None;
        for place in self.in_order(work) {
            match place.keep(work) {
                Ok(copy) => return Ok(copy),
                Err(why) => _ = first.get_or_insert(why),
            }
        }
        Err(first.unwrap_or(NotKept::NoPlace))
    }

    /// Копии, о которых человеку ещё не говорили, самая свежая первая. `projects` — проекты, рядом с которыми тоже стоит посмотреть.
    pub fn untold(&self, projects: &[PathBuf]) -> Vec<PathBuf> {
        let mut folders: Vec<_> = projects.iter().filter_map(|path| path.parent()).collect();
        folders.sort_unstable();
        folders.dedup();
        let beside = folders.into_iter().map(|folder| Place {
            folder: folder.to_owned(),
            kind: Kind::BesideProject,
        });
        let places: Vec<_> = self.known().chain(beside).collect();
        let mut copies: Vec<_> = places.iter().flat_map(Place::untold).collect();
        copies.sort_unstable_by(|one, other| other.cmp(one));
        copies.dedup();
        copies.into_iter().map(|(_, copy)| copy).collect()
    }

    /// Человек о копии знает. Сама она остаётся ему.
    pub fn is_told(copy: &Path) {
        let note = Note::of(copy).unwrap_or_default();
        let told = Note {
            is_told: true,
            ..note
        };
        if let Err(error) = told.write(copy) {
            say(format_args!(
                "{} will be told about again: {error}",
                copy.display()
            ));
        }
    }

    /// Оставляет записку о пропавшей работе там, где её найдёт следующий запуск. `None` — записать не удалось и её.
    pub fn note_lost(&self, lost: &Lost) -> Option<PathBuf> {
        let bytes = serde_json::to_vec(lost).ok()?;
        // Два окна могут потерять одно и то же имя в один миг.
        let name = format!(".{}.{}{LOST}", lost.project, std::process::id());
        self.known().find_map(|place| {
            place.prepare().ok()?;
            let note = place.folder.join(&name);
            document::atomic_file::replace(&note, &bytes).ok()?;
            Some(note)
        })
    }

    /// Записки о пропавшей работе, оставшиеся с прошлых запусков.
    pub fn lost(&self) -> Vec<(PathBuf, Lost)> {
        let notes = self.known().flat_map(|place| place.notes(LOST));
        let read = notes.filter_map(|(_, note)| {
            let lost = serde_json::from_slice(&fs::read(&note).ok()?).ok()?;
            Some((note, lost))
        });
        read.collect()
    }
}

#[cfg(test)]
#[path = "copies_tests.rs"]
mod tests;
