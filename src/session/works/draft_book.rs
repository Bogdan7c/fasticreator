//! Книга черновиков: что из написанного ещё не принято и чьё оно.
//!
//! ```text
//! <папка>/<запуск>/lock            замок: программа жива
//! <папка>/<запуск>/17              черновик: где лежит и каким файлом заведён
//! <папка>/made/<заказ>-<запуск>-18 поставленный файл, которого ещё не приняли
//! ```
//!
//! За каждую пометку кто-то отвечает: работа, пока идёт, или запуск, пока жив. Чужого не берут и не убирают: файл, которого ждёт соседняя работа,
//! пропал бы у неё из-под рук. Берут только то, что осталось от мёртвых.
use super::{
    drafts::not_written,
    own_draft::{OwnDraft, sweep_away},
    tools::FileLook,
    underway::Steps,
};
use document::{atomic_file, file_identity::FileIdentity};
use protocol::Refusal;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs::{self, File, TryLockError},
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::Builder,
    time::{SystemTime, UNIX_EPOCH},
};

/// С этого начинается имя всякого черновика, а дальше в нём страница его запуска и номер. Номер процесса система раздаёт снова, а страница не повторяется
/// никогда. Уборка трогает только черновики своей страницы, что бы ни говорила пометка, и только пока это те самые файлы.
const DRAFT: &str = ".fasticreator-draft-";
/// Сколько байт читать за раз, когда считают сумму.
const CHUNK: usize = 1 << 20;
/// Сколько дел стоит в очереди к уборке. Не настройка: это предел памяти, и до него доходит только мёртвый диск.
const CHORES_KEPT: usize = 1_024;
/// Файл, замок на котором держит живая программа.
const LOCK: &str = "lock";
/// Папка пометок о поставленном, но ещё не принятом.
const MADE: &str = "made";

#[cfg(test)]
type BeforeChore = Arc<dyn Fn(&Disk) + Send + Sync>;

/// Копия — та же самая книга.
#[derive(Clone)]
pub struct DraftBook(Arc<Book>);

struct Book {
    folder: PathBuf,
    /// Страница этого запуска. Заводят её с первым черновиком: на диск за ней идёт служба, а не тот, кто собирает программу.
    page: Mutex<Option<Page>>,
    last: AtomicU64,
    /// Пометки о поставленном, за которые сейчас отвечает чья-то работа.
    held: Mutex<HashSet<PathBuf>>,
    /// Файлы, названные по содержимому, которые поставил этот запуск, какими они встали. Вторая работа о том же узнаёт по ним своё, не читая файла заново.
    by_content: Mutex<HashMap<PathBuf, FileLook>>,
    /// Места, у которых прямо сейчас что-то делают.
    spots: Mutex<HashMap<PathBuf, Weak<Spot>>>,
    /// Очереди к тем, кто убирает в стороне, у каждого диска своя: зависший держит только своих. Заводят такого с первым делом, и живёт он, пока жива книга.
    cleaners: Mutex<HashMap<Disk, SyncSender<Chore>>>,
    /// Сколько дел с диском ещё не сделано.
    chores: Arc<AtomicUsize>,
    /// Проверка стоит в начале каждого такого дела: так зависает диск.
    #[cfg(test)]
    before_chore: Mutex<Option<BeforeChore>>,
    /// Проверка стоит сразу за записью пометки: так долго её пишет задумавшийся диск.
    #[cfg(test)]
    once_marked: Mutex<Option<Box<dyn Fn() + Send>>>,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Закрывают её, ничего на диске не трогая: он мог и зависнуть, а ждала бы его вся программа, уже уходя. Замок отпускает сама система, а папку убирает следующий запуск.
struct Page {
    folder: PathBuf,
    /// Пока он держится, чужая уборка сюда не придёт.
    _lock: File,
}

/// Пометка о черновике. Уходит вместе с ним.
pub(super) struct Noted(PathBuf);

impl Drop for Noted {
    fn drop(&mut self) {
        remove(&self.0);
    }
}

/// Пометка о поставленном. Пока она в руках, чужим этот файл не станет.
pub(super) struct Mark {
    path: PathBuf,
    book: DraftBook,
}

impl Mark {
    /// Готовое приняли, или его и нет: помнить больше нечего. Ходит на диск.
    pub fn erase(self) {
        remove(&self.path);
    }

    pub fn book(&self) -> DraftBook {
        self.book.clone()
    }
}

impl Drop for Mark {
    /// Сама пометка остаётся: пригодится повтору того же заказа.
    fn drop(&mut self) {
        lock(&self.book.0.held).remove(&self.path);
    }
}

/// Черновик, о котором помнят, пока он есть.
#[derive(Serialize, Deserialize)]
struct Begun {
    draft: String,
    /// Каким файлом он заведён. `None` — система о нём не сказала, и убирать его некому.
    created: Option<FileIdentity>,
}

/// Поставленное, о котором помнят до приёма.
#[derive(Serialize, Deserialize)]
struct Made {
    place: PathBuf,
    size: u64,
    /// Время записи, наносекунды от начала 1970 года. Переезд его не меняет.
    written: Option<u64>,
    /// Сумма содержимого. Размер и время совпадают и у чужого файла.
    sum: String,
}

impl Made {
    /// Лежит ли там до сих пор то самое, и каким его застали.
    fn is_still_there(&self, steps: Option<&Steps>) -> io::Result<Option<FileLook>> {
        let look = FileLook::at(self.place.clone());
        // Ссылка — уже не то, что ставили: файл за ней чужой, хотя бы внутри лежало то же самое.
        let found = match fs::symlink_metadata(&self.place) {
            Ok(found) => found,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        // Читать гигабайты ради заведомо другого незачем.
        if found.len() != self.size || written_at(&found) != self.written {
            return Ok(None);
        }
        let sum = sum_of(File::open(&self.place)?, steps)?;
        Ok((sum == self.sum && look.is_same()).then_some(look))
    }
}

/// Место, куда ставят файлы. Каждое своё: мёртвый диск держит только того, кто пришёл на него же.
#[derive(Default)]
pub(super) struct Spot(Mutex<()>);

impl Spot {
    pub fn enter(&self) -> MutexGuard<'_, ()> {
        lock(&self.0)
    }
}

/// Диск, насколько его видно без похода на него.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Disk {
    /// Тот, где сама книга: стереть пометку.
    OfTheBook,
    Device(u64),
    /// Номера система не говорит: судят по началу пути, «C:» или «\\\\сервер\\папка».
    Root(OsString),
}

impl Disk {
    pub fn of_path(path: &Path) -> Self {
        let root = path.components().next();
        Self::Root(
            root.map(|root| root.as_os_str().to_owned())
                .unwrap_or_default(),
        )
    }
}

/// Дело с диском в стороне.
type Chore = Box<dyn FnOnce() + Send>;

/// Несделанное дело: сделали его или бросили — его больше нет.
struct Counted(Arc<AtomicUsize>);

impl Counted {
    fn one_more(chores: &Arc<AtomicUsize>) -> Self {
        chores.fetch_add(1, Ordering::AcqRel);
        Self(Arc::clone(chores))
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Поток, который убирает. Уходит вместе с книгой.
fn start_cleaner() -> io::Result<SyncSender<Chore>> {
    let (cleaner, chores) = mpsc::sync_channel::<Chore>(CHORES_KEPT);
    let thread = Builder::new().name("works-cleanup".to_owned());
    thread.spawn(move || chores.iter().for_each(|chore| chore()))?;
    Ok(cleaner)
}

impl DraftBook {
    pub fn at(folder: PathBuf) -> Self {
        Self(Arc::new(Book {
            folder,
            page: Mutex::default(),
            last: AtomicU64::new(0),
            held: Mutex::default(),
            by_content: Mutex::default(),
            spots: Mutex::default(),
            cleaners: Mutex::default(),
            chores: Arc::default(),
            #[cfg(test)]
            before_chore: Mutex::default(),
            #[cfg(test)]
            once_marked: Mutex::default(),
        }))
    }

    /// Делает это в стороне. Работа уже кончена, и ждать диска здесь некому: ни предел молчания, ни смотритель зависшего поверх неё не заметят. Поток у каждого
    /// диска один, а очередь к нему конечна: тот, что перестал отвечать, не съест всю память и все потоки и не тронет соседей. Не влезло — остаётся, как есть: пометка
    /// безвредна и достанется следующему запуску, а лишний файл лучше пропавшего.
    pub(super) fn aside(&self, disk: Disk, chore: impl FnOnce() + Send + 'static) {
        let counted = Counted::one_more(&self.0.chores);
        #[cfg(test)]
        let stop = {
            let (stop, disk) = (lock(&self.0.before_chore).clone(), disk.clone());
            move || stop.iter().for_each(|stop| stop(&disk))
        };
        let chore: Chore = Box::new(move || {
            #[cfg(test)]
            stop();
            chore();
            drop(counted);
        });
        let left = {
            let mut cleaners = lock(&self.0.cleaners);
            if !cleaners.contains_key(&disk) {
                match start_cleaner() {
                    Ok(new) => drop(cleaners.insert(disk.clone(), new)),
                    Err(error) => eprintln!("Лишнее на диске убрать некому: {error}"),
                }
            }
            let left = match cleaners.get(&disk) {
                Some(own) => own.try_send(chore).err(),
                None => Some(TrySendError::Disconnected(chore)),
            };
            if matches!(left, Some(TrySendError::Disconnected(_))) {
                // Того потока больше нет: следующему делу заведут новый.
                cleaners.remove(&disk);
            }
            left
        };
        // Вместе с делом отпускают и пометку, а за ней стоит замок самой книги.
        drop(left);
    }

    /// Все такие дела сделаны.
    pub(super) fn is_tidy(&self) -> bool {
        self.0.chores.load(Ordering::Acquire) == 0
    }

    /// Каждое следующее дело начнёт с этого.
    #[cfg(test)]
    pub(super) fn before_chores(&self, deed: impl Fn(&Disk) + Send + Sync + 'static) {
        *lock(&self.0.before_chore) = Some(Arc::new(deed));
    }

    /// Случится, пока пишут каждую следующую пометку.
    #[cfg(test)]
    pub(super) fn once_marked(&self, deed: impl Fn() + Send + 'static) {
        *lock(&self.0.once_marked) = Some(Box::new(deed));
    }

    /// Дверь к этому месту. Сверить файл и тут же убрать или заменить его — два шага, и работа, вставшая между ними, потеряла бы своё.
    pub(super) fn spot(&self, place: &Path) -> Arc<Spot> {
        let mut spots = lock(&self.0.spots);
        spots.retain(|_, spot| spot.strong_count() > 0);
        let known = spots.get(place).and_then(Weak::upgrade);
        known.unwrap_or_else(|| {
            let spot = Arc::<Spot>::default();
            spots.insert(place.to_owned(), Arc::downgrade(&spot));
            spot
        })
    }

    /// Файл с таким именем поставил этот же запуск, и вот каким.
    pub(super) fn known_at(&self, place: &Path) -> Option<FileLook> {
        lock(&self.0.by_content).get(place).cloned()
    }

    pub(super) fn remember(&self, place: &Path, look: FileLook) {
        lock(&self.0.by_content).insert(place.to_owned(), look);
    }

    fn next(&self) -> u64 {
        self.0.last.fetch_add(1, Ordering::Relaxed)
    }

    /// Заводит пустой черновик в этой папке.
    pub(super) fn begin(
        &self,
        folder: &Path,
        extension: Option<OsString>,
    ) -> Result<(OwnDraft, Noted), Refusal> {
        let page = self.page().map_err(|error| not_written(folder, &error))?;
        let number = self.next();
        let mut name = OsString::from(format!("{}{number}", drafts_of(&page)));
        if let Some(extension) = extension {
            // Чем писать, многие узнают по расширению.
            name.push(".");
            name.push(extension);
        }
        let draft = folder.join(name);
        // Пометка — после черновика: в ней сказано, каким он заведён. Не записалась — черновик уходит сам.
        let begun = fs::create_dir_all(folder)
            .and_then(|()| OwnDraft::create(draft.clone()))
            .and_then(|file| Ok((note(&page.join(number.to_string()), &file)?, file)));
        let (noted, file) = begun.map_err(|error| not_written(&draft, &error))?;
        Ok((file, noted))
    }

    /// Папка страницы этого запуска.
    fn page(&self) -> io::Result<PathBuf> {
        let mut page = lock(&self.0.page);
        if let Some(page) = &*page {
            return Ok(page.folder.clone());
        }
        let new = new_page(&self.0.folder)?;
        let folder = new.folder.clone();
        *page = Some(new);
        Ok(folder)
    }

    /// Новое имя пометки о таком заказе. Запуск в нём назван, чтобы было видно, чья она.
    fn mark_of(&self, order: &str) -> io::Result<PathBuf> {
        let page = self.page()?;
        let run = page.file_name().and_then(|run| run.to_str());
        let name = format!("{order}-{}-{}", run.unwrap_or_default(), self.next());
        Ok(self.0.folder.join(MADE).join(name))
    }

    /// Помечает файл, который вот-вот встанет на место. Упадёт программа между ними — пометка ни на что не укажет, и это безвредно.
    pub(super) fn mark(
        &self,
        made_for: &str,
        (draft, sum): (&Path, &str),
        place: &Path,
    ) -> Result<Mark, Refusal> {
        let marked = fs::metadata(draft).and_then(|found| {
            let made = Made {
                place: place.to_owned(),
                size: found.len(),
                written: written_at(&found),
                sum: sum.to_owned(),
            };
            fs::create_dir_all(self.0.folder.join(MADE))?;
            let mark = self.hold(self.mark_of(&order_of(made_for))?);
            atomic_file::replace(&mark.path, &serde_json::to_vec(&made)?)?;
            #[cfg(test)]
            lock(&self.0.once_marked).iter().for_each(|deed| deed());
            Ok(mark)
        });
        marked.map_err(|error| not_written(place, &error))
    }

    fn hold(&self, path: PathBuf) -> Mark {
        lock(&self.0.held).insert(path.clone());
        let book = self.clone();
        Mark { path, book }
    }

    /// Файл, который для того же самого уже поставили, но не приняли, вместе с пометкой. Читает его целиком: стал другим — это чужой файл, и ни брать, ни трогать
    /// его нельзя. `steps` спрашивают на каждом куске.
    pub(super) fn left_for(
        &self,
        made_for: &str,
        steps: Option<&Steps>,
    ) -> Option<(FileLook, Mark)> {
        let order = order_of(made_for);
        let marks = fs::read_dir(self.0.folder.join(MADE)).ok()?;
        for mark in marks.flatten() {
            let name = mark.file_name().to_str().and_then(MarkName::read);
            let Some(mark) = name
                .filter(|name| name.order == order && !name.is_unfinished)
                .and_then(|name| self.take_over(&mark.path(), &name))
            else {
                continue;
            };
            let made = fs::read(&mark.path).ok();
            let made = made.and_then(|known| serde_json::from_slice::<Made>(&known).ok());
            let Some(made) = made else {
                mark.erase();
                continue;
            };
            match made.is_still_there(steps) {
                Ok(Some(look)) => return Some((look, mark)),
                Ok(None) => mark.erase(),
                // Диск не ответил или велели остановиться: тот ли это файл, неизвестно.
                Err(_) => drop(mark),
            }
        }
        None
    }

    /// Берёт пометку себе. `None` — за неё отвечает кто-то живой, или её взяли раньше: переименовать её выйдет только у одного.
    fn take_over(&self, mark: &Path, name: &MarkName) -> Option<Mark> {
        if lock(&self.0.held).contains(mark) || self.is_alive_elsewhere(&name.run) {
            return None;
        }
        let own = self.hold(self.mark_of(&name.order).ok()?);
        fs::rename(mark, &own.path).ok()?;
        Some(own)
    }

    /// Эту ли страницу ведёт сам этот запуск.
    fn is_own(&self, run: &str) -> bool {
        let folder = self.0.folder.join(run);
        let page = lock(&self.0.page);
        page.as_ref().is_some_and(|page| page.folder == folder)
    }

    /// Жива ли другая программа, которая вела эту страницу. Своя жива всегда, но за брошенное своими работами в ней уже никто не отвечает.
    fn is_alive_elsewhere(&self, run: &str) -> bool {
        if self.is_own(run) {
            return false;
        }
        match File::open(self.0.folder.join(run).join(LOCK)) {
            // Замков здесь не бывает — чья пометка, не узнать, и её не трогают.
            Ok(held) => held.try_lock().is_err(),
            Err(error) => error.kind() != io::ErrorKind::NotFound,
        }
    }

    /// Убирает черновики запусков, которые кончились не по-хорошему. Ходит на диск, в том числе на давно отключённый: зовут в своём потоке.
    pub(super) fn sweep(&self) {
        let Ok(pages) = fs::read_dir(&self.0.folder) else {
            // Книги ещё нет.
            return;
        };
        for page in pages.flatten() {
            if page.file_name() == MADE {
                self.sweep_made(&page.path());
            } else {
                sweep_page(&page.path());
            }
        }
    }

    /// Файла по пометке уже нет — нет смысла и в ней. Сам файл не трогают, каким бы лишним он ни казался. Пометку живого запуска тоже: файл, может быть,
    /// как раз встаёт. А ту, которую ещё пишут, — и свою.
    fn sweep_made(&self, folder: &Path) {
        let marks = fs::read_dir(folder).into_iter().flatten().flatten();
        for mark in marks {
            let path = mark.path();
            let Some(name) = mark.file_name().to_str().and_then(MarkName::read) else {
                // Имя не наше, и файл не наш.
                continue;
            };
            let is_held = lock(&self.0.held).contains(&path);
            let is_being_written = name.is_unfinished && self.is_own(&name.run);
            if is_held || is_being_written || self.is_alive_elsewhere(&name.run) {
                continue;
            }
            if name.is_unfinished {
                remove(&path);
                continue;
            }
            let made = fs::read(&path).ok();
            let made = made.and_then(|known| serde_json::from_slice::<Made>(&known).ok());
            if made.is_none_or(|made| !made.place.exists()) {
                remove(&path);
            }
        }
    }
}

/// Имя пометки о поставленном: `<заказ>-<запуск>-<номер>`. Пишет её [`atomic_file::replace`], и пока та не дописана, за номером стоит ещё и окончание
/// временного файла.
struct MarkName {
    order: String,
    /// Имя страницы того запуска.
    run: String,
    is_unfinished: bool,
}

impl MarkName {
    fn read(name: &str) -> Option<Self> {
        let (order, rest) = name.split_once('-')?;
        let (run, last) = rest.rsplit_once('-')?;
        let (number, ending) = last.split_once('.').unwrap_or((last, ""));
        number.parse::<u64>().ok()?;
        Some(Self {
            order: order.to_owned(),
            run: run.to_owned(),
            is_unfinished: !ending.is_empty(),
        })
    }
}

/// Страница запуска. Чужая уборка могла прийти, пока замка на ней ещё не было, поэтому после замка смотрят, цела ли она.
fn new_page(book: &Path) -> io::Result<Page> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let started = now.unwrap_or_default().as_nanos();
    for attempt in 0..u32::MAX {
        let folder = book.join(format!("{}-{started}-{attempt}", std::process::id()));
        fs::create_dir_all(&folder)?;
        let lock = folder.join(LOCK);
        let held = File::create(&lock)?;
        // Где замков не бывает, там никто и не уберёт: уборка без замка не работает.
        let is_ours = !matches!(held.try_lock(), Err(TryLockError::WouldBlock));
        if is_ours && lock.exists() {
            return Ok(Page {
                folder,
                _lock: held,
            });
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn sweep_page(folder: &Path) {
    // Замка нет — запуск только заводит страницу. Замок держат — запуск жив.
    let Ok(lock) = File::open(folder.join(LOCK)) else {
        return;
    };
    if lock.try_lock().is_err() {
        return;
    }
    let marks = fs::read_dir(folder).into_iter().flatten().flatten();
    for mark in marks.filter(|mark| mark.file_name() != LOCK) {
        if let Some((draft, created)) = draft_named_in(&mark.path(), &drafts_of(folder)) {
            sweep_away(&draft, created.as_ref());
        }
        remove(&mark.path());
    }
    remove(&folder.join(LOCK));
    let _ = fs::remove_dir(folder);
}

/// С чего начинаются имена черновиков этой страницы.
fn drafts_of(page: &Path) -> String {
    let run = page.file_name().unwrap_or_default().to_string_lossy();
    format!("{DRAFT}{run}-")
}

/// Записывает на странице, где лежит черновик и который это файл.
fn note(place: &Path, draft: &OwnDraft) -> io::Result<Noted> {
    let begun = Begun {
        // Имя, которое не записать текстом, уборка потом просто не найдёт.
        draft: draft.path().to_string_lossy().into_owned(),
        created: draft.created().copied(),
    };
    fs::write(place, serde_json::to_vec(&begun)?)?;
    Ok(Noted(place.to_owned()))
}

/// Черновик, о котором говорит пометка. Имя у него этой же страницы, иначе это не её черновик, а испорченная пометка.
fn draft_named_in(mark: &Path, own: &str) -> Option<(PathBuf, Option<FileIdentity>)> {
    let begun: Begun = serde_json::from_slice(&fs::read(mark).ok()?).ok()?;
    let draft = PathBuf::from(begun.draft);
    let is_own = draft.file_name()?.to_str()?.starts_with(own);
    is_own.then_some((draft, begun.created))
}

/// Сумма содержимого. Читает целиком, и на каждом куске спрашивает, не пора ли бросить: ответ тогда — ошибка `Interrupted`.
pub(super) fn sum_of(mut file: File, steps: Option<&Steps>) -> io::Result<String> {
    let mut sum = Sha256::new();
    let mut chunk = vec![0; CHUNK];
    loop {
        if steps.is_some_and(Steps::should_stop) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let read = file.read(&mut chunk)?;
        if read == 0 {
            return Ok(hex(&sum.finalize()));
        }
        sum.update(&chunk[..read]);
    }
}

fn order_of(made_for: &str) -> String {
    hex(&Sha256::digest(made_for))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn written_at(found: &fs::Metadata) -> Option<u64> {
    let written = found.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(written.as_nanos()).ok()
}

pub(super) fn remove(file: &Path) {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            eprintln!("{} не убран: {error}", file.display());
        }
        _ => {}
    }
}
