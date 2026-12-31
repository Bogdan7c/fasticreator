//! Куда кладут копии работы и как их находит следующий запуск.
//!
//! Мест несколько, и пробуют их по порядку: диск бывает полон, а папка — закрыта. Временная папка системы бывает и в памяти: копия в ней
//! лучше, чем ничего, но перезагрузки не переживёт, и сбережённой такая работа не считается. Не вышло нигде — остаётся записка
//! `.имя.lost` о том, что пропало: следующий запуск её покажет.
use super::{
    copies::{BESIDE_ROOM, KeptCopy, NOTE, NotKept, Work},
    in_time::within,
    names::Wanted,
};
use crate::{
    personal_home::Home,
    project_file::{FILE_EXTENSION, FilePrint},
    terminal::say,
};
use document::{
    atomic_file::{LONGEST_NAME, fit_name, sibling_name},
    file_lock::{FileLock, NoLock},
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

/// Сколько ждать каждого места для копии. Не настройка: исправный диск отвечает за доли секунды, а зависшее место не должно отнять
/// время у следующего. Сама копия к этому мигу уже собрана.
pub const PLACE_ANSWERS_WITHIN: Duration = Duration::from_secs(2);

const FOLDER: &str = "Unsaved projects";
/// Чем кончаются имена записок о пропавшем.
const LOST: &str = ".lost";

/// Сколько копия проживёт на своём месте.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifetime {
    /// Пока её не уберут.
    Lasting,
    /// До перезагрузки: папка лежит в памяти, а не на диске.
    UntilRestart,
}

/// Одно место для копий.
#[derive(Debug, Clone)]
struct Place {
    folder: PathBuf,
    kind: Kind,
    is_in_memory: fn(&Path) -> bool,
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
    /// Спрашивают только о временной папке системы: её выбрали мы. Личную папку и папку проекта выбрал сам человек, и что с ними
    /// станет, он знает.
    fn lifetime(&self) -> Lifetime {
        match self.kind == Kind::Temporary && (self.is_in_memory)(&self.folder) {
            true => Lifetime::UntilRestart,
            false => Lifetime::Lasting,
        }
    }

    /// Кладёт копию под именем проекта. Прежних копий не затирает: занято — рядом встаёт «имя 2».
    ///
    /// Диск мог ответить и тогда, когда ждать его перестали и сберегли уже более новое. Прежней копии рядом не оставляют.
    fn keep(&self, work: &Work) -> Result<KeptCopy, NotKept> {
        self.prepare()?;
        if work.is_outdated() {
            return Err(NotKept::Outdated);
        }
        let copy = KeptCopy::put(self.free_place(work.name(), work)?, work)?;
        #[cfg(test)]
        work.is_written();
        if work.is_outdated() {
            copy.withdraw();
            return Err(NotKept::Outdated);
        }
        Ok(copy)
    }

    /// Занимает свободное имя. Файл заводят сразу: два окна, которые система закрывает в один миг, выбрали бы одно и то же.
    fn free_place(&self, name: &str, work: &Work) -> Result<PathBuf, NotKept> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        // Права у копии на всю жизнь те, с какими завели файл.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, self.rights(work));
        #[cfg(not(unix))]
        let _ = work;
        // Пометка «несохранённая копия» и номер остаются целыми: режется только имя проекта.
        let marker = match self.kind {
            Kind::BesideProject => " (unsaved copy)",
            Kind::Own | Kind::Temporary => "",
        };
        for number in 1_u32.. {
            let ending = match number {
                1 => format!("{marker}.{FILE_EXTENSION}"),
                number => format!("{marker} {number}.{FILE_EXTENSION}"),
            };
            let room = LONGEST_NAME - BESIDE_ROOM - ending.len();
            let mut name = fit_name(OsStr::new(name), room).into_owned();
            name.push(ending);
            let place = self.folder.join(name);
            match options.open(&place) {
                Ok(_) => return Ok(place),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        Err(NotKept::NoPlace)
    }

    /// Копия — для одного хозяина. Рядом с проектом она ещё и не доступнее его самого: папка может быть общей, а проект закрыт.
    #[cfg(unix)]
    fn rights(&self, work: &Work) -> u32 {
        use std::os::unix::fs::MetadataExt as _;
        const OWNER: u32 = 0o600;
        // Без этого права мы не открыли бы её и сами.
        const OWNER_READS: u32 = 0o400;
        // В других местах о проекте не спрашивают: его диск, может быть, и завис.
        let project = work.former();
        let project = project.filter(|_| self.kind == Kind::BesideProject);
        let theirs = project.and_then(|path| fs::metadata(path).ok());
        OWNER & theirs.map_or(OWNER, |file| file.mode()) | OWNER_READS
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

    fn untold(&self) -> impl Iterator<Item = (SystemTime, LeftCopy)> {
        let copies = self.notes(NOTE).into_iter();
        copies.filter_map(|(name, _)| {
            let copy = self.folder.join(name);
            // Копию могли и убрать. А та, что открыта в соседнем окне, уже нашла человека.
            let written_at = fs::metadata(&copy).ok()?.modified().ok()?;
            let print = KeptCopy::untold(&copy).filter(|_| !is_open(&copy))?;
            Some((written_at, LeftCopy { path: copy, print }))
        })
    }
}

/// Копия, которую нашли или запомнили.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftCopy {
    pub path: PathBuf,
    /// Что в ней лежало тогда. Открывают именно это: пока человек думал, под её именем мог оказаться и другой проект.
    pub print: FilePrint,
}

impl From<LeftCopy> for Wanted {
    fn from(copy: LeftCopy) -> Self {
        Self {
            path: copy.path,
            seen: Some(copy.print),
        }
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

/// Лежит ли папка в памяти: перезагрузка её сотрёт. Самой папки может ещё не быть, тогда смотрят на ту, где её заведут.
#[cfg(target_os = "linux")]
fn is_in_memory(folder: &Path) -> bool {
    /// Номера файловых систем в памяти: tmpfs и ramfs. Их назначило ядро Linux.
    const IN_MEMORY: [u32; 2] = [0x0102_1994, 0x8584_58f6];
    let found = folder
        .ancestors()
        .find_map(|folder| rustix::fs::statfs(folder).ok());
    found.is_some_and(|disk| u32::try_from(disk.f_type).is_ok_and(|kind| IN_MEMORY.contains(&kind)))
}

/// Здесь временные папки лежат на диске.
#[cfg(not(target_os = "linux"))]
fn is_in_memory(_: &Path) -> bool {
    false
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
    /// Копия, которой перезагрузки не пережить. Нашлась она при запуске — ничего ещё не пропало.
    #[serde(default)]
    pub copy: Option<PathBuf>,
}

impl Lost {
    fn at(note: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(note).ok()?).ok()
    }
}

/// Куда класть работу, которой нет места в своём файле. По умолчанию — никуда: так живут проверки.
#[derive(Debug, Clone)]
pub struct SafePlaces {
    own: Option<PathBuf>,
    temporary: Vec<PathBuf>,
    /// Недавние проекты: копия могла лечь и рядом с ними.
    recent: Vec<PathBuf>,
    is_in_memory: fn(&Path) -> bool,
}

impl Default for SafePlaces {
    fn default() -> Self {
        Self::of(None, [])
    }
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
        Self {
            own,
            temporary,
            recent: Vec::new(),
            is_in_memory,
        }
    }

    /// То же, а оставшиеся копии ищут ещё и рядом с этими проектами.
    pub fn near(mut self, projects: &[PathBuf]) -> Self {
        self.recent = projects.to_vec();
        self
    }

    /// Временная папка самих проверок бывает и на диске, и в памяти: здесь об этом говорят прямо.
    #[cfg(test)]
    pub fn that_live(mut self, lifetime: Lifetime) -> Self {
        self.is_in_memory = match lifetime {
            Lifetime::Lasting => |_| false,
            Lifetime::UntilRestart => |_| true,
        };
        self
    }

    /// То же, а о временной папке отвечает `ask`: проверка сама решает, когда диск ответит.
    #[cfg(test)]
    pub fn that_answer(mut self, ask: fn(&Path) -> bool) -> Self {
        self.is_in_memory = ask;
        self
    }

    /// Личная папка и ничего больше.
    #[cfg(test)]
    pub fn within(own: &Path) -> Self {
        Self::of(Some(own.to_owned()), [])
    }

    /// Места, о которых знают без всякого проекта.
    fn known(&self) -> impl Iterator<Item = Place> {
        let is_in_memory = self.is_in_memory;
        let place = move |folder: &PathBuf, kind| Place {
            folder: folder.join(FOLDER),
            kind,
            is_in_memory,
        };
        let own = self.own.iter().map(move |own| place(own, Kind::Own));
        let temporary = self.temporary.iter();
        own.chain(temporary.map(move |folder| place(folder, Kind::Temporary)))
    }

    /// Папка этого проекта.
    fn beside(&self, folder: &Path) -> Place {
        Place {
            folder: folder.to_owned(),
            kind: Kind::BesideProject,
            is_in_memory: self.is_in_memory,
        }
    }

    /// Куда пробовать класть эту работу, по порядку: личная папка, рядом с самим проектом, временная папка системы.
    fn in_order(&self, work: &Work) -> Vec<Place> {
        let mut places: Vec<_> = self.known().collect();
        let project = work.former().and_then(Path::parent);
        if let Some(folder) = project {
            let is_own = |place: &&Place| place.kind == Kind::Own;
            let at = places.iter().filter(is_own).count();
            places.insert(at, self.beside(folder));
        }
        places
    }

    /// Сколько проживёт копия, которая уже лежит. Спрашивает диск.
    pub fn lifetime_of(&self, copy: &Path) -> Lifetime {
        let mut places = self.known();
        let place = places.find(|place| copy.parent() == Some(&*place.folder));
        place.map_or(Lifetime::Lasting, |place| place.lifetime())
    }

    /// Кладёт копию в первое место, которое её примет и где она проживёт `wanted`. Каждого ждут не дольше `patience`. Ошибка — первая:
    /// дальше пробовали уже запасные места.
    pub fn keep(
        &self,
        work: &Arc<Work>,
        wanted: Lifetime,
        patience: &dyn Fn() -> Duration,
    ) -> Result<KeptCopy, NotKept> {
        // Срок дан диску, а не сборке: копия большого проекта собирается дольше, чем его ждут второпях.
        work.prepare();
        let mut first = None;
        for place in self.in_order(work) {
            let work = work.clone();
            let put = move || (place.lifetime() == wanted).then(|| place.keep(&work));
            match within(patience, put).unwrap_or(Some(Err(NotKept::TooSlow))) {
                Some(Ok(copy)) => return Ok(copy),
                Some(Err(why)) => _ = first.get_or_insert(why),
                None => {}
            }
        }
        Err(first.unwrap_or(NotKept::NoPlace))
    }

    /// Надёжная копия без спешки: проверкам торопиться некуда.
    #[cfg(test)]
    pub fn keep_calmly(&self, work: Work) -> Result<KeptCopy, NotKept> {
        self.keep(&Arc::new(work), Lifetime::Lasting, &|| {
            Duration::from_secs(30)
        })
    }

    /// То же, что [`Self::left_copies`], одними именами.
    #[cfg(test)]
    pub fn untold(&self, projects: &[PathBuf]) -> Vec<PathBuf> {
        let copies = self.left_copies(projects).into_iter();
        copies.map(|copy| copy.path).collect()
    }

    /// Копии, о которых человеку ещё не говорили, самая свежая первая. `projects` — файлы, рядом с которыми стоит посмотреть, кроме
    /// недавних проектов.
    pub fn left_copies(&self, projects: &[PathBuf]) -> Vec<LeftCopy> {
        let projects = projects.iter().chain(&self.recent);
        let mut folders: Vec<_> = projects.filter_map(|path| path.parent()).collect();
        folders.sort_unstable();
        folders.dedup();
        let known: Vec<_> = self.known().collect();
        // Копия могла лечь и в одно из своих мест, а доверяют им по-своему.
        folders.retain(|folder| !known.iter().any(|place| place.folder == *folder));
        let beside = folders.into_iter().map(|folder| self.beside(folder));
        let places: Vec<_> = known.into_iter().chain(beside).collect();
        let mut copies: Vec<_> = places.iter().flat_map(Place::untold).collect();
        let when = |(written_at, copy): &(SystemTime, LeftCopy)| (*written_at, copy.path.clone());
        copies.sort_unstable_by_key(|copy| std::cmp::Reverse(when(copy)));
        copies.dedup();
        copies.into_iter().map(|(_, copy)| copy).collect()
    }

    /// Оставляет записку о пропавшей работе там, где её найдёт следующий запуск. `None` — записать не удалось и её.
    pub fn note_lost(&self, lost: &Lost) -> Option<PathBuf> {
        let bytes = serde_json::to_vec(lost).ok()?;
        // Два окна могут потерять одно и то же имя в один миг.
        let ending = format!(".{}{LOST}", std::process::id());
        let name = sibling_name(OsStr::new(&lost.project), ".", &ending);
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
            let lost = Lost::at(&note)?;
            if lost.copy.as_ref().is_some_and(|copy| copy.exists()) {
                // Компьютер не перезагружали, и копия на месте. О ней и спросят, а пропажи никакой нет.
                let _ = Self::forget_lost(&note, &lost);
                return None;
            }
            Some((note, lost))
        });
        read.collect()
    }

    /// То же, а не вышло — остаётся сказать об этом тому, кто читает терминал: при следующем запуске о пропаже расскажут ещё раз.
    pub fn forget_or_tell(note: &Path, lost: &Lost) {
        if let Err(error) = Self::forget_lost(note, lost) {
            say(format_args!("{} stays: {error}", note.display()));
        }
    }

    /// Убирает записку о пропаже, если в ней сказано именно это.
    pub fn forget_lost(note: &Path, lost: &Lost) -> io::Result<()> {
        match Lost::at(note).as_ref() == Some(lost) {
            true => fs::remove_file(note),
            false => Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "places_tests.rs"]
mod tests;
