//! Куда кладут копии работы и как их находит следующий запуск.
//!
//! Мест несколько, и пробуют их по порядку: диск бывает полон, а папка — закрыта. Временная папка системы бывает и в памяти: копия в ней
//! лучше, чем ничего, но перезагрузки не переживёт, и сбережённой такая работа не считается. Не вышло нигде — остаётся записка
//! `.имя.lost` о том, что пропало: следующий запуск её покажет.
#[cfg(test)]
mod disk;
mod leftovers;

#[cfg(test)]
pub use disk::Step;
pub use leftovers::{LeftOver, Offered, Search};

#[cfg(test)]
use disk::{DiskUnderCopies, Unfinished, WaitsAtMost};

use super::{
    copies::{BESIDE_ROOM, KeptCopy, NotKept, Work},
    in_time::within_or,
    names::Wanted,
};
use crate::{
    personal_home::Home,
    project_file::{FILE_EXTENSION, FilePrint, WorkMarks},
    terminal::say,
};
use document::atomic_file::{LONGEST_NAME, fit_name, sibling_name};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsStr,
    fs::{self, OpenOptions},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// Сколько ждать каждого места для копии. Не настройка: исправный диск отвечает за доли секунды, а зависшее место не должно отнять
/// время у следующего. Сама копия к этому мигу уже собрана.
pub const PLACE_ANSWERS_WITHIN: Duration = Duration::from_secs(2);

const FOLDER: &str = "Unsaved projects";
/// Чем кончаются имена записок о пропавшем.
const LOST: &str = ".lost";
/// И записок о копиях, о которых человек знает, а записать это рядом с ними нельзя: папка закрыта.
const TOLD: &str = ".told";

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
    keeps_discarded_for: Duration,
    files_answer_within: Duration,
    #[cfg(test)]
    disk: DiskUnderCopies,
    #[cfg(test)]
    offers_open: bool,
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
        // Не собралась — и места не занимают.
        work.prepared()?;
        let copy = KeptCopy::in_a_blank(self.free_place(work.name(), work)?, work)?;
        if let Err(why) = self.lay(&copy, work) {
            copy.has_not_landed();
            return Err(why);
        }
        #[cfg(test)]
        work.is_written();
        if work.is_outdated() {
            copy.withdraw();
            return Err(NotKept::Outdated);
        }
        Ok(copy)
    }

    /// Сбережено — значит легли обе: и копия, и записка о ней.
    fn lay(&self, copy: &KeptCopy, work: &Work) -> Result<(), NotKept> {
        #[cfg(test)]
        self.disk.comes_to(Step::Note, copy.path())?;
        copy.lay_the_note()?;
        #[cfg(test)]
        self.disk.comes_to(Step::Copy, copy.path())?;
        copy.lay_itself(work)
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

/// Имя записки о копии, о которой человек знает.
fn told_name(copy: &LeftCopy) -> String {
    format!(".{}{TOLD}", copy.print)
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
    /// Какая это была работа. Нашлась она в копии или в файле — ничего не пропало.
    #[serde(default, skip_serializing_if = "WorkMarks::is_empty")]
    pub marks: WorkMarks,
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
    /// Сколько лежит копия работы, которую человек сохранять отказался.
    keeps_discarded_for: Duration,
    files_answer_within: Duration,
    places_answer_within: Duration,
    is_in_memory: fn(&Path) -> bool,
    #[cfg(test)]
    disk: DiskUnderCopies,
    /// Каждого места ждут не дольше этого, что бы ни просили.
    #[cfg(test)]
    waits_at_most: WaitsAtMost,
    /// Сколько копий ещё пишут, в том числе те, которых уже не ждут.
    #[cfg(test)]
    unfinished: Unfinished,
    /// Предлагать и то, что открыто: окна, которое это держит, в следующем запуске уже не будет.
    #[cfg(test)]
    offers_open: bool,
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
            keeps_discarded_for: Duration::MAX,
            files_answer_within: leftovers::FILES_ANSWER_WITHIN,
            places_answer_within: leftovers::PLACES_ANSWER_WITHIN,
            is_in_memory,
            #[cfg(test)]
            disk: DiskUnderCopies::default(),
            #[cfg(test)]
            waits_at_most: WaitsAtMost::default(),
            #[cfg(test)]
            unfinished: Unfinished::default(),
            #[cfg(test)]
            offers_open: false,
        }
    }

    /// То же, а оставшиеся копии ищут ещё и рядом с этими проектами.
    pub fn near(mut self, projects: &[PathBuf]) -> Self {
        self.recent = projects.to_vec();
        self
    }

    /// То же, а копии работы, которую человек сохранять отказался, дольше этого не лежат. Не сказано — лежат всегда.
    pub fn keeping_discarded_for(mut self, patience: Duration) -> Self {
        self.keeps_discarded_for = patience;
        self
    }

    /// Места, о которых знают без всякого проекта.
    fn known(&self) -> impl Iterator<Item = Place> {
        let own = self.own.iter().map(|own| (own, Kind::Own));
        let temporary = self.temporary.iter();
        let all = own.chain(temporary.map(|folder| (folder, Kind::Temporary)));
        all.map(|(folder, kind)| self.place(folder.join(FOLDER), kind))
    }

    fn place(&self, folder: PathBuf, kind: Kind) -> Place {
        Place {
            folder,
            kind,
            is_in_memory: self.is_in_memory,
            keeps_discarded_for: self.keeps_discarded_for,
            files_answer_within: self.files_answer_within,
            #[cfg(test)]
            disk: self.disk.clone(),
            #[cfg(test)]
            offers_open: self.offers_open,
        }
    }

    /// Папка этого проекта.
    fn beside(&self, folder: &Path) -> Place {
        self.place(folder.to_owned(), Kind::BesideProject)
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
    ///
    /// Место, которого не дождались, могло ответить и потом: тогда копия достаётся `late`.
    pub fn keep(
        &self,
        work: &Arc<Work>,
        wanted: Lifetime,
        patience: &dyn Fn() -> Duration,
        late: &Arc<dyn Fn(KeptCopy) + Send + Sync>,
    ) -> Result<KeptCopy, NotKept> {
        #[cfg(test)]
        let patience: &dyn Fn() -> Duration = &|| patience().min(self.waits_at_most.now());
        // Срок дан диску, а не сборке: копия большого проекта собирается дольше, чем его ждут второпях.
        work.prepare();
        let mut first = None;
        for place in self.in_order(work) {
            let work = work.clone();
            let put = move || (place.lifetime() == wanted).then(|| place.keep(&work));
            let late = late.clone();
            #[cfg(test)]
            let (putting, hearing) = (self.unfinished.begin(), self.unfinished.begin());
            #[cfg(test)]
            let put = move || {
                let _putting = putting;
                put()
            };
            let late = move |put| {
                #[cfg(test)]
                let _hearing = hearing;
                if let Some(Ok(copy)) = put {
                    late(copy);
                }
            };
            let put = within_or(patience, put, late);
            match put.unwrap_or(Some(Err(NotKept::TooSlow))) {
                Some(Ok(copy)) => return Ok(copy),
                Some(Err(why)) => _ = first.get_or_insert(why),
                None => {}
            }
        }
        Err(first.unwrap_or(NotKept::NoPlace))
    }

    /// О копии снова надо спросить.
    pub(super) fn forgets_told(&self, copy: &LeftCopy) {
        for place in self.known() {
            // Обычно такой записки и нет.
            let _ = fs::remove_file(place.folder.join(told_name(copy)));
        }
    }

    /// О копии спрашивать больше не станут. Рядом с ней этого не записать, поэтому записывают в первое место, которое примет. Не приняло ни одно —
    /// спросят ещё раз.
    pub(super) fn remembers_told(&self, copy: &LeftCopy) {
        let Ok(bytes) = serde_json::to_vec(copy) else {
            return;
        };
        let name = told_name(copy);
        let is_noted = self.known().any(|place| {
            let note = place.folder.join(&name);
            place.prepare().is_ok() && document::atomic_file::replace(&note, &bytes).is_ok()
        });
        if !is_noted {
            let path = copy.path.display();
            say(format_args!("{path} will be told about again"));
        }
    }

    /// Где искать оставшееся. `projects` — файлы, рядом с которыми стоит посмотреть, кроме недавних проектов.
    fn to_search(&self, projects: &[PathBuf]) -> Vec<Place> {
        let projects = projects.iter().chain(&self.recent);
        let mut folders: Vec<_> = projects.filter_map(|path| path.parent()).collect();
        folders.sort_unstable();
        folders.dedup();
        let known: Vec<_> = self.known().collect();
        // Копия могла лечь и в одно из своих мест, а доверяют им по-своему.
        folders.retain(|folder| !known.iter().any(|place| place.folder == *folder));
        let beside = folders.into_iter().map(|folder| self.beside(folder));
        known.into_iter().chain(beside).collect()
    }

    /// Лежит ли этот файл там, куда кладут одни копии: обычному проекту здесь не место.
    pub(super) fn is_among_copies(&self, file: &Path) -> bool {
        let folder = file.parent();
        self.known().any(|place| folder == Some(&*place.folder))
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
