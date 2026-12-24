//! Уход за кешем: сколько места занял каждый вид расчётов, общий предел и очистка по просьбе.
//!
//! Диск обходит отдельный поток: окно только спрашивает последний ответ.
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
    Covers,
    CameraMotion,
    /// Края кадров из соседних.
    Edges,
    Transcripts,
}

impl CacheKind {
    pub const ALL: [Self; 5] = [
        Self::CleanVoices,
        Self::Covers,
        Self::CameraMotion,
        Self::Edges,
        Self::Transcripts,
    ];

    /// Имя папки внутри кеша.
    pub(crate) const fn folder(self) -> &'static str {
        match self {
            Self::CleanVoices => "clean-voices",
            Self::Covers => "veils",
            Self::CameraMotion => "camera-motion",
            Self::Edges => "edges",
            Self::Transcripts => "transcripts",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::CleanVoices => "Clean voices",
            Self::Covers => "Objects in front of titles",
            Self::CameraMotion => "Camera motion",
            Self::Edges => "Filled edges",
            Self::Transcripts => "Recognized speech",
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

enum Task {
    /// Уместить кеш в предел и сказать, сколько он занимает.
    Fit {
        limit: u64,
    },
    Clear(CacheKind),
}

/// Просьбы к потоку, который ходит на диск. Поток кончается вместе с этим значением.
pub(crate) struct CacheCare {
    tasks: Sender<Task>,
    answers: Receiver<CacheUsage>,
}

impl CacheCare {
    /// `wake` будит окно, когда готов новый ответ.
    pub(crate) fn start(home: PathBuf, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let (tasks, orders) = channel();
        let (reply, answers) = channel();
        let work = move || {
            for task in orders {
                match task {
                    Task::Fit { limit } => report("не уместился", fit(&home, limit)),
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

    pub(crate) fn fit(&self, limit: u64) {
        self.ask(Task::Fit { limit });
    }

    pub(crate) fn clear(&self, kind: CacheKind) {
        self.ask(Task::Clear(kind));
    }

    /// Самый свежий ответ, если с прошлого раза он появился.
    pub(crate) fn news(&self) -> Option<CacheUsage> {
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
            pieces.push(Piece { path, bytes, used });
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

/// Убирает самое давнее, пока всё вместе не уместится в `limit` байт.
fn fit(home: &Path, limit: u64) -> io::Result<()> {
    let mut pieces = Vec::new();
    for kind in CacheKind::ALL {
        pieces.extend(pieces_of(&home.join(kind.folder()))?);
    }
    pieces.sort_by_key(|piece| piece.used);
    let mut whole: u64 = pieces.iter().map(|piece| piece.bytes).sum();
    for piece in pieces {
        // Часы могли перевести назад: такое тоже считаем свежим.
        let is_recent = piece.used.elapsed().map_or(true, |age| age < RECENT);
        if whole <= limit || is_recent {
            break;
        }
        remove(&piece.path)?;
        whole -= piece.bytes;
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
