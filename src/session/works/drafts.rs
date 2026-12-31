//! Готовые файлы, которые ещё не на своём месте.
//!
//! Служба пишет черновик рядом с местом ([`DraftFile`]), а место ему даёт образец. Сначала ядро под замком сверяет входы, права и отмену, и только
//! потом файл переезжает: одним движением и только на свободное место. Правку, ради которой он сделан, отвергли — файл убирают ([`Placed`]). Поэтому
//! отменённое и устаревшее не оставляет на диске ничего, а чужого не затирает.
//!
//! На случай, если программа упадёт, о каждом черновике и о каждом поставленном файле, которого ещё не приняли, есть пометка в [`DraftBook`]. Черновики
//! при следующем запуске убирают. Поставленный файл не трогают: принять его могли в последний миг, и стереть нужное хуже, чем оставить лишнее. Но тот же
//! заказ возьмёт его готовым ([`DraftBook::made_before`]).
use document::atomic_file;
use kernel::{NotPublished, reasons};
use protocol::{Refusal, RefusalCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
    ffi::OsString,
    fs::{self, File, TryLockError},
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

/// С этого начинается имя всякого черновика. Уборка трогает только такие, что бы ни говорила пометка.
const DRAFT: &str = ".fasticreator-draft-";
/// Файл, замок на котором держит живая программа.
const LOCK: &str = "lock";
/// Папка пометок о поставленном, но ещё не принятом.
const MADE: &str = "made";
/// Сколько байт читать за раз, когда считают имя по содержимому.
const CHUNK: usize = 1 << 20;

/// Готовое, которому осталось занять своё место.
pub trait Draft: Send {
    /// Где оно окажется. Правка вправе назвать этот файл, хотя его ещё нет. `None` — называть его в правке незачем.
    fn place(&self) -> Option<&Path> {
        None
    }

    /// Даёт готовому его имя. Зовут один раз, вне замка и только с разрешения ядра. Обратно этого уже не взять, поэтому здесь один переезд, а всё
    /// долгое — раньше.
    fn publish(self: Box<Self>) -> Result<Placed, Refusal>;
}

/// Готовое на своём месте, но ещё не принятое. Бросили — его убирают: ради чего его делали, того не вышло.
#[must_use = "брошенное убирают с места"]
pub struct Placed(Option<PlacedFile>);

struct PlacedFile {
    place: PathBuf,
    /// Пометка о непринятом уходит вместе с ним.
    _made: Mark,
}

impl Placed {
    /// Такого не убирают, чем бы работа ни кончилась: модель нужна всем, а чужой файл не наш.
    pub const fn for_good() -> Self {
        Self(None)
    }

    /// Готовое приняли.
    pub fn keep(mut self) {
        drop(self.0.take());
    }
}

impl Drop for Placed {
    fn drop(&mut self) {
        if let Some(file) = &self.0 {
            remove(&file.place);
        }
    }
}

/// Ставит готовое на место, когда разрешит `begin`. Не разрешили — черновики исчезают вместе с `drafts`. Не встал один — убирают и те, что встали
/// раньше.
pub(super) fn publish(
    drafts: Vec<Box<dyn Draft>>,
    begin: impl FnOnce() -> Result<(), NotPublished>,
) -> Result<Vec<Placed>, NotPublished> {
    begin()?;
    let drafts = drafts.into_iter();
    let placed: Result<_, _> = drafts.map(Draft::publish).collect();
    placed.map_err(NotPublished::Refused)
}

/// Куда встанет файл.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// Сюда и только сюда. Занято — отказ: чужого не заменяют.
    Exactly(PathBuf),
    /// В эту папку, под именем по содержимому. Такой там уже есть — второй ни к чему.
    ByContent { folder: PathBuf, extension: String },
}

impl Place {
    fn folder(&self) -> &Path {
        match self {
            Self::Exactly(place) => place.parent().unwrap_or(Path::new(".")),
            Self::ByContent { folder, .. } => folder,
        }
    }

    fn extension(&self) -> Option<OsString> {
        match self {
            Self::Exactly(place) => place.extension().map(ToOwned::to_owned),
            Self::ByContent { extension, .. } => Some(extension.into()),
        }
    }
}

/// Файл, который ещё пишут. Лежит в папке будущего места: переезд между дисками был бы уже копированием. Бросили — его нет.
pub struct DraftFile {
    draft: PathBuf,
    /// Пометка уходит после самого черновика.
    _noted: Mark,
    place: Place,
    book: DraftBook,
    made_for: String,
}

impl DraftFile {
    /// Сюда и пишут. Файл уже есть и пуст.
    pub fn path(&self) -> &Path {
        &self.draft
    }

    /// Дописано. Имя обещает, что внутри всё на месте, поэтому сначала данные доходят до диска. Дальше файл не меняют.
    pub fn seal(self) -> Result<ReadyFile, Refusal> {
        let not_sealed = |error: io::Error| not_written(&self.draft, &error);
        let file = File::open(&self.draft).map_err(not_sealed)?;
        file.sync_all().map_err(not_sealed)?;
        let place = match &self.place {
            Place::Exactly(place) => place.clone(),
            Place::ByContent { folder, extension } => {
                let name = name_by_content(file).map_err(not_sealed)?;
                folder.join(format!("{name}.{extension}"))
            }
        };
        Ok(ReadyFile { place, draft: self })
    }
}

impl Drop for DraftFile {
    /// После переезда по прежнему имени уже пусто.
    fn drop(&mut self) {
        remove(&self.draft);
    }
}

/// Дописанный файл, который ждёт места.
pub struct ReadyFile {
    place: PathBuf,
    draft: DraftFile,
}

impl Draft for ReadyFile {
    fn place(&self) -> Option<&Path> {
        Some(&self.place)
    }

    fn publish(self: Box<Self>) -> Result<Placed, Refusal> {
        let Self { place, draft } = *self;
        // Раньше переезда: упадёт программа между ними — пометка ни на что не укажет, и это безвредно.
        let made = draft
            .book
            .mark_made(&draft.made_for, &draft.draft, &place)?;
        match atomic_file::settle(&draft.draft, &place) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let is_same = matches!(draft.place, Place::ByContent { .. })
                    && size_of(&place) == size_of(&draft.draft);
                return if is_same {
                    // То же содержимое положил кто-то раньше. Это не наш файл, и убирать его не нам.
                    Ok(Placed::for_good())
                } else {
                    Err(Refusal::new(RefusalCode::Conflict).because(reasons::PLACE_TAKEN))
                };
            }
            Err(error) => return Err(not_written(&place, &error)),
        }
        // С этого мига файл убирают, если дальше что-нибудь не выйдет, хотя бы и сама запись папки.
        let not_synced = |error: io::Error| not_written(&place, &error);
        let placed = Placed(Some(PlacedFile {
            place: place.clone(),
            _made: made,
        }));
        sync_folder(draft.place.folder()).map_err(not_synced)?;
        Ok(placed)
    }
}

/// Файл прежнего запуска: его поставили, а принять не успели. Делать второй раз не надо, осталось принять.
pub struct MadeBefore {
    place: PathBuf,
    made: Mark,
}

impl Draft for MadeBefore {
    fn place(&self) -> Option<&Path> {
        Some(&self.place)
    }

    fn publish(mut self: Box<Self>) -> Result<Placed, Refusal> {
        Ok(Placed(Some(PlacedFile {
            place: std::mem::take(&mut self.place),
            _made: std::mem::take(&mut self.made),
        })))
    }
}

impl Drop for MadeBefore {
    /// До приёма не дошло и в этот раз. Файл лежит, где лежал, и пометка о нём ещё пригодится.
    fn drop(&mut self) {
        self.made.0 = None;
    }
}

/// Пометка в книге. Пока она есть, дело не закончено. Пустая не помечает ничего.
#[derive(Debug, Default)]
struct Mark(Option<PathBuf>);

impl Drop for Mark {
    fn drop(&mut self) {
        if let Some(mark) = &self.0 {
            remove(mark);
        }
    }
}

/// Книга черновиков программы. Копия — та же самая книга.
///
/// ```text
/// <папка>/<запуск>/lock    замок: программа жива
/// <папка>/<запуск>/17      путь черновика
/// <папка>/made/<заказ>     поставленный файл, которого ещё не приняли
/// ```
#[derive(Clone)]
pub struct DraftBook(Arc<Book>);

struct Book {
    folder: PathBuf,
    /// Страница этого запуска. Заводят её с первым черновиком: на диск за ней идёт служба, а не тот, кто собирает программу.
    page: Mutex<Option<Page>>,
    last: AtomicU64,
}

struct Page {
    folder: PathBuf,
    /// Пока он держится, чужая уборка сюда не придёт.
    _lock: File,
}

impl Drop for Page {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.folder.join(LOCK));
        // Осталась пометка — останется и папка: уберут при следующем запуске.
        let _ = fs::remove_dir(&self.folder);
    }
}

/// Поставленное, о котором помнят до приёма.
#[derive(Serialize, Deserialize)]
struct Made {
    place: PathBuf,
    size: u64,
    /// Время записи, наносекунды от начала 1970 года. Переезд его не меняет.
    written: Option<u64>,
}

impl DraftBook {
    pub fn at(folder: PathBuf) -> Self {
        Self(Arc::new(Book {
            folder,
            page: Mutex::default(),
            last: AtomicU64::new(0),
        }))
    }

    /// Заводит пустой черновик рядом с местом. `made_for` — из чего и как делают файл: по этим словам его узнает повтор того же заказа. Ревизий и
    /// номеров работы среди них не бывает: после перезапуска они начинаются сначала, и чужое сошло бы за своё.
    pub fn draft(&self, place: Place, made_for: &str) -> Result<DraftFile, Refusal> {
        let number = self.0.last.fetch_add(1, Ordering::Relaxed);
        let mut name = OsString::from(format!("{DRAFT}{}-{number}", std::process::id()));
        if let Some(extension) = place.extension() {
            // Чем писать, многие узнают по расширению.
            name.push(".");
            name.push(extension);
        }
        let draft = place.folder().join(name);
        let made = fs::create_dir_all(place.folder())
            .and_then(|()| self.note(number, &draft))
            .and_then(|noted| File::create_new(&draft).map(|_| noted));
        let noted = made.map_err(|error| not_written(&draft, &error))?;
        Ok(DraftFile {
            draft,
            _noted: noted,
            place,
            book: self.clone(),
            made_for: made_for.to_owned(),
        })
    }

    /// Файл, который прежний запуск сделал ради того же и не успел принять. Изменился с тех пор — это уже не он.
    pub fn made_before(&self, made_for: &str) -> Option<MadeBefore> {
        let mark = self.mark_of(made_for);
        let known = fs::read(&mark).ok()?;
        let mark = Mark(Some(mark));
        let made: Made = serde_json::from_slice(&known).ok()?;
        let found = fs::metadata(&made.place).ok()?;
        let is_same = found.len() == made.size && written_at(&found) == made.written;
        is_same.then_some(MadeBefore {
            place: made.place,
            made: mark,
        })
    }

    /// Убирает черновики запусков, которые кончились не по-хорошему. Ходит на диск, в том числе на давно отключённый: зовут в своём потоке.
    pub fn sweep(&self) {
        let Ok(pages) = fs::read_dir(&self.0.folder) else {
            // Книги ещё нет.
            return;
        };
        for page in pages.flatten() {
            let folder = page.path();
            if page.file_name() == MADE {
                sweep_made(&folder);
            } else {
                sweep_page(&folder);
            }
        }
    }

    fn page(&self) -> MutexGuard<'_, Option<Page>> {
        self.0.page.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn note(&self, number: u64, draft: &Path) -> io::Result<Mark> {
        let folder = {
            let mut page = self.page();
            if page.is_none() {
                *page = Some(new_page(&self.0.folder)?);
            }
            page.as_ref().map(|page| page.folder.clone())
        };
        let mark = folder.unwrap_or_default().join(number.to_string());
        fs::write(&mark, draft.as_os_str().as_encoded_bytes())?;
        Ok(Mark(Some(mark)))
    }

    fn mark_of(&self, made_for: &str) -> PathBuf {
        let name = hex(&Sha256::digest(made_for));
        self.0.folder.join(MADE).join(name)
    }

    fn mark_made(&self, made_for: &str, draft: &Path, place: &Path) -> Result<Mark, Refusal> {
        let mark = self.mark_of(made_for);
        let marked = fs::metadata(draft).and_then(|found| {
            let made = Made {
                place: place.to_owned(),
                size: found.len(),
                written: written_at(&found),
            };
            fs::create_dir_all(self.0.folder.join(MADE))?;
            atomic_file::replace(&mark, &serde_json::to_vec(&made)?)
        });
        marked.map_err(|error| not_written(&mark, &error))?;
        Ok(Mark(Some(mark)))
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
        if let Some(draft) = draft_named_in(&mark.path()) {
            remove(&draft);
        }
        remove(&mark.path());
    }
    remove(&folder.join(LOCK));
    let _ = fs::remove_dir(folder);
}

/// Черновик, о котором говорит пометка. Имя у него наше, иначе это не черновик, а испорченная пометка.
fn draft_named_in(mark: &Path) -> Option<PathBuf> {
    let known = fs::read(mark).ok()?;
    let draft = PathBuf::from(String::from_utf8(known).ok()?);
    let name = draft.file_name()?.to_str()?;
    name.starts_with(DRAFT).then_some(draft)
}

/// Файла по пометке уже нет — нет смысла и в ней. Сам файл не трогают, каким бы лишним он ни казался.
fn sweep_made(folder: &Path) {
    let marks = fs::read_dir(folder).into_iter().flatten().flatten();
    for mark in marks {
        let made = fs::read(mark.path()).ok();
        let made = made.and_then(|known| serde_json::from_slice::<Made>(&known).ok());
        if made.is_none_or(|made| !made.place.exists()) {
            remove(&mark.path());
        }
    }
}

fn name_by_content(mut file: File) -> io::Result<String> {
    let mut sum = Sha256::new();
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = file.read(&mut chunk)?;
        if read == 0 {
            return Ok(hex(&sum.finalize()));
        }
        sum.update(&chunk[..read]);
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn size_of(file: &Path) -> Option<u64> {
    fs::metadata(file).ok().map(|found| found.len())
}

fn written_at(found: &fs::Metadata) -> Option<u64> {
    let written = found.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(written.as_nanos()).ok()
}

/// Новое имя живёт в папке, и до диска доходит вместе с ней.
fn sync_folder(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    return File::open(folder)?.sync_all();
    #[cfg(not(unix))]
    {
        let _ = folder;
        Ok(())
    }
}

fn remove(file: &Path) {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            eprintln!("{} не убран: {error}", file.display());
        }
        _ => {}
    }
}

/// Путь остаётся владельцу, а заказчику — вид беды.
fn not_written(place: &Path, error: &io::Error) -> Refusal {
    eprintln!("{} не записан: {error}", place.display());
    Refusal::new(RefusalCode::Failed)
        .because(reasons::RESULT_NOT_STORED)
        .with("why", error.kind().to_string())
}
