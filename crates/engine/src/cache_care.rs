//! Уход за кешем: сколько места занял каждый вид расчётов, общий предел и очистка по просьбе.
//!
//! Диск обходит отдельный поток: окно только спрашивает последний ответ.
use media_engine::stacks::OUTDATED_MARK;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, SystemTime},
};

/// Этим пользовались только что: убирать такое ради места нельзя, его тут же посчитали бы снова.
const RECENT: Duration = Duration::from_secs(10 * 60);
/// Длина имени готового расчёта: отпечаток того, из чего он сделан.
const NAME_LENGTH: usize = 16;

/// Что лежит в кеше.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheKind {
    CleanVoices,
    /// Маски вырезанных предметов.
    Cutouts,
    Covers,
    CameraMotion,
    /// Края кадров из соседних.
    Edges,
    /// Файлы, из которых убран шум.
    CleanFootage,
    /// Файлы, которым прибавили деталей.
    DetailedFootage,
    /// Кадры, нарисованные между кадрами файла.
    SmoothFrames,
    /// Готовые кадры монтажа.
    Frames,
    /// Кадры для проверки по исходникам.
    Originals,
    /// Лёгкие копии тяжёлых файлов.
    Proxies,
    Transcripts,
    /// Физика, посчитанная впрок.
    Physics,
}

impl CacheKind {
    pub const ALL: [Self; 13] = [
        Self::CleanVoices,
        Self::Cutouts,
        Self::Covers,
        Self::CameraMotion,
        Self::Edges,
        Self::CleanFootage,
        Self::DetailedFootage,
        Self::SmoothFrames,
        Self::Frames,
        Self::Originals,
        Self::Proxies,
        Self::Transcripts,
        Self::Physics,
    ];

    /// Имя папки внутри кеша.
    pub const fn folder(self) -> &'static str {
        match self {
            Self::CleanVoices => "clean-voices",
            Self::Cutouts => "cutouts",
            Self::Covers => "veils",
            Self::CameraMotion => "camera-motion",
            Self::Edges => "edges",
            Self::CleanFootage => "clean-footage",
            Self::DetailedFootage => "detailed-footage",
            Self::SmoothFrames => "smooth-frames",
            Self::Frames => "frames",
            Self::Originals => "originals",
            Self::Proxies => "proxies",
            Self::Transcripts => "transcripts",
            Self::Physics => "physics",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::CleanVoices => "Clean voices",
            Self::Cutouts => "Object masks",
            Self::Covers => "Objects in front of titles",
            Self::CameraMotion => "Camera motion",
            Self::Edges => "Filled edges",
            Self::CleanFootage => "Clean footage",
            Self::DetailedFootage => "Detailed footage",
            Self::SmoothFrames => "Smooth frames",
            Self::Frames => "Rendered frames",
            Self::Originals => "Checks from originals",
            Self::Proxies => "Proxies",
            Self::Transcripts => "Recognized speech",
            Self::Physics => "Prepared physics",
        }
    }
}

/// Сколько байт занимает каждый вид, в порядке [`CacheKind::ALL`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheUsage(pub [u64; CacheKind::ALL.len()]);

impl CacheUsage {
    pub fn whole(&self) -> u64 {
        self.0.iter().sum()
    }
}

/// Что можно держать в кеше.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Allowance {
    /// Больше этого, в байтах, кеш не занимает.
    pub limit: u64,
    /// Столько места хорошо бы держать свободным под новую работу. Ради него уходит только то, что
    /// открытому проекту не нужно.
    pub room: u64,
    /// Когда открыли проект: нужное ему с тех пор отмечено.
    pub opened: SystemTime,
    /// Сколько хранить кадры, которые больше не подходят монтажу. `None` — пока есть место.
    pub keep_outdated: Option<Duration>,
    /// Сколько хранить то, чем не пользуются. `None` — пока есть место.
    pub keep_unused: Option<Duration>,
}

enum Task {
    /// Прибрать кеш по правилам и сказать, сколько он занимает.
    Tidy(Allowance),
    Clear(CacheKind),
}

/// Сколько весит каждая полка сейчас. Ходит на диск, поэтому окну здесь не место: его ответы приходят из [`CacheCare`].
pub(crate) fn weigh_cache(home: &Path) -> CacheUsage {
    measure(home)
}

/// Просьбы к потоку, который ходит на диск. Поток кончается вместе с этим значением.
pub struct CacheCare {
    tasks: Sender<Task>,
    answers: Receiver<CacheUsage>,
}

impl CacheCare {
    /// `wake` будит окно, когда готов новый ответ.
    pub fn start(home: PathBuf, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let (tasks, orders) = channel();
        let (reply, answers) = channel();
        let work = move || {
            for task in orders {
                match task {
                    Task::Tidy(allowance) => report("не прибран", tidy(&home, &allowance)),
                    Task::Clear(kind) => report("не очищен", clear(&home.join(kind.folder()))),
                }
                if reply.send(measure(&home)).is_err() {
                    return;
                }
                wake();
            }
        };
        std::thread::Builder::new()
            .name("cache-care".into())
            .spawn(work)?;
        Ok(Self { tasks, answers })
    }

    pub fn tidy(&self, allowance: Allowance) {
        self.ask(Task::Tidy(allowance));
    }

    pub fn clear(&self, kind: CacheKind) {
        self.ask(Task::Clear(kind));
    }

    /// Самый свежий ответ, если с прошлого раза он появился.
    pub fn news(&self) -> Option<CacheUsage> {
        self.answers.try_iter().last()
    }

    fn ask(&self, task: Task) {
        if self.tasks.send(task).is_err() {
            eprintln!("Поток ухода за кешем остановился");
        }
    }
}

fn report(what: &str, outcome: io::Result<()>) {
    if let Err(error) = outcome {
        eprintln!("Кеш {what}: {error}");
    }
}

/// Один готовый расчёт: файл или папка.
struct Piece {
    path: PathBuf,
    bytes: u64,
    used: SystemTime,
    /// С какого времени не подходит монтажу. `None` — подходит, или об этом никто не сказал.
    outdated: Option<SystemTime>,
}

/// Сколько прошло с `then`. Часы могли перевести назад: тогда считаем, что нисколько.
fn age(then: SystemTime) -> Duration {
    then.elapsed().unwrap_or_default()
}

impl Piece {
    fn is_recent(&self) -> bool {
        age(self.used) < RECENT
    }

    /// Вышел ли срок по правилам хранения.
    fn has_expired(&self, allowance: &Allowance) -> bool {
        let is_over = |keep: Option<Duration>, since| keep.is_some_and(|keep| age(since) >= keep);
        let is_outdated = |since| is_over(allowance.keep_outdated, since);
        self.outdated.is_some_and(is_outdated) || is_over(allowance.keep_unused, self.used)
    }
}

/// Готовые расчёты папки. Чужого и недописанного здесь не видно, поэтому и удалить его нельзя.
fn pieces_of(folder: &Path) -> io::Result<Vec<Piece>> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut pieces = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let name = path.file_name().and_then(|name| name.to_str());
        let is_ours = name.is_some_and(|name| {
            name.len() == NAME_LENGTH && name.bytes().all(|letter| letter.is_ascii_hexdigit())
        });
        if !is_ours {
            continue;
        }
        // Пока мы смотрели, файл мог убрать сам движок.
        if let Some((bytes, used)) = weigh(&path)? {
            // Пометка появляется сама и сама же снимается: нет её — кусок годен.
            let mark = fs::metadata(path.join(OUTDATED_MARK));
            let outdated = mark.and_then(|mark| mark.modified()).ok();
            pieces.push(Piece {
                path,
                bytes,
                used,
                outdated,
            });
        }
    }
    Ok(pieces)
}

/// Размер и последнее использование. У папки последним считается самый свежий её файл.
fn weigh(path: &Path) -> io::Result<Option<(u64, SystemTime)>> {
    let about = match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        about => about?,
    };
    let used = about.modified()?;
    if !about.is_dir() {
        return Ok(Some((about.len(), used)));
    }
    let (mut bytes, mut latest) = (0, used);
    for entry in fs::read_dir(path)? {
        if let Some((size, used)) = weigh(&entry?.path())? {
            bytes += size;
            latest = latest.max(used);
        }
    }
    Ok(Some((bytes, latest)))
}

fn measure(home: &Path) -> CacheUsage {
    CacheUsage(CacheKind::ALL.map(|kind| {
        let pieces = pieces_of(&home.join(kind.folder())).unwrap_or_else(|error| {
            eprintln!("Папка кеша {} не читается: {error}", kind.folder());
            Vec::new()
        });
        pieces.iter().map(|piece| piece.bytes).sum()
    }))
}

/// Убирает всё, чему вышел срок, а потом самое ненужное, пока остальное не уместится в предел.
fn tidy(home: &Path, allowance: &Allowance) -> io::Result<()> {
    let mut pieces = Vec::new();
    for kind in CacheKind::ALL {
        pieces.extend(pieces_of(&home.join(kind.folder()))?);
    }
    // Сначала то, что уже не подходит монтажу, потом давно забытое.
    pieces.sort_by_key(|piece| (piece.outdated.is_none(), piece.used));
    let mut whole: u64 = pieces.iter().map(|piece| piece.bytes).sum();
    for piece in pieces {
        let is_foreign = piece.used < allowance.opened && !piece.is_recent();
        let is_spare = piece.outdated.is_some() || is_foreign;
        let is_crowded = whole > allowance.limit && !piece.is_recent()
            || whole.saturating_add(allowance.room) > allowance.limit && is_spare;
        if is_crowded || piece.has_expired(allowance) {
            remove(&piece.path)?;
            whole -= piece.bytes;
        }
    }
    Ok(())
}

fn clear(folder: &Path) -> io::Result<()> {
    for piece in pieces_of(folder)? {
        remove(&piece.path)?;
    }
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    let outcome = if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    match outcome {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        outcome => outcome,
    }
}

#[cfg(test)]
#[path = "cache_care_tests.rs"]
mod tests;
