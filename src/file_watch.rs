//! Поток, который читает файлы проекта и замечает, что они изменились: рисунки SVG, таблицы.
//!
//! Файлы обходят по времени, а не по событиям файловой системы: их единицы, а обход одинаково работает на
//! сетевых дисках и когда программа подменяет файл целиком.
use media_engine::playback::Wake;
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::{Duration, SystemTime},
};

/// Что прочитали или почему не вышло. Слова — для человека.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FileNews<T> {
    pub(crate) path: PathBuf,
    pub(crate) wanted: Wanted,
    pub(crate) content: Result<T, String>,
}

/// Зачем файл читали.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// Его ввозят.
    Import,
    /// Он уже в проекте, и за ним следят.
    Watched,
}

enum Order {
    Import(PathBuf),
    /// Файлы, за которыми следить с этого мига.
    Watch(Vec<PathBuf>),
}

pub(crate) struct FileWatch<T> {
    orders: Sender<Order>,
    news: Receiver<FileNews<T>>,
    /// За чем поток следит сейчас.
    watched: Vec<PathBuf>,
}

impl<T: Send + 'static> FileWatch<T> {
    /// `every` — как часто смотреть, не изменился ли файл; `read` превращает содержимое файла в то, что нужно
    /// проекту, или говорит, что с ним не так; `wake` будит окно.
    pub(crate) fn start(
        name: &str,
        every: Duration,
        wake: Wake,
        read: impl Fn(&Path, &[u8]) -> Result<T, String> + Send + 'static,
    ) -> io::Result<Self> {
        let (orders, inbox) = channel();
        let (outbox, news) = channel();
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let mut watched = Watched::default();
                let read = |path: PathBuf, wanted: Wanted| {
                    let content = fs::read(&path).map_err(|error| plain_words(&error));
                    let content = content.and_then(|content| read(&path, &content));
                    FileNews {
                        path,
                        wanted,
                        content,
                    }
                };
                loop {
                    let fresh = match inbox.recv_timeout(every) {
                        Ok(Order::Import(path)) => vec![read(path, Wanted::Import)],
                        Ok(Order::Watch(paths)) => {
                            watched.keep(paths);
                            watched.look(&read)
                        }
                        Err(RecvTimeoutError::Timeout) => watched.look(&read),
                        Err(RecvTimeoutError::Disconnected) => return,
                    };
                    for news in fresh {
                        if outbox.send(news).is_err() {
                            return;
                        }
                        wake();
                    }
                }
            })?;
        Ok(Self {
            orders,
            news,
            watched: Vec::new(),
        })
    }

    /// `false` — поток погиб, и читать некому.
    pub(crate) fn import(&self, path: PathBuf) -> bool {
        self.orders.send(Order::Import(path)).is_ok()
    }

    /// Следит ровно за этими файлами. Каждый новый читается сразу: пока проект был закрыт, он мог
    /// измениться.
    pub(crate) fn watch(&mut self, mut paths: Vec<PathBuf>) {
        paths.sort_unstable();
        paths.dedup();
        if paths != self.watched && self.orders.send(Order::Watch(paths.clone())).is_ok() {
            self.watched = paths;
        }
    }

    pub(crate) fn news(&self) -> Option<FileNews<T>> {
        self.news.try_recv().ok()
    }
}

/// Размер и время правки файла. `None` — файла нет.
type Stamp = Option<(u64, Option<SystemTime>)>;

fn stamp_of(path: &Path) -> Stamp {
    let facts = fs::metadata(path).ok()?;
    Some((facts.len(), facts.modified().ok()))
}

/// Файлы и их приметы при последнем чтении.
#[derive(Default)]
struct Watched(HashMap<PathBuf, Option<Stamp>>);

impl Watched {
    fn keep(&mut self, paths: Vec<PathBuf>) {
        let mut before = std::mem::take(&mut self.0);
        let kept = paths.into_iter().map(|path| {
            let known = before.remove(&path).flatten();
            (path, known)
        });
        self.0 = kept.collect();
    }

    /// Читает всё, что изменилось с прошлого раза.
    fn look<T>(&mut self, read: &impl Fn(PathBuf, Wanted) -> FileNews<T>) -> Vec<FileNews<T>> {
        let mut fresh = Vec::new();
        for (path, known) in &mut self.0 {
            let now = stamp_of(path);
            if known.replace(now) != Some(now) {
                fresh.push(read(path.clone(), Wanted::Watched));
            }
        }
        fresh
    }
}

/// Обычные беды с файлом — без кодов и терминов системы.
fn plain_words(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "it was moved, renamed or deleted".to_owned(),
        io::ErrorKind::PermissionDenied => "there is no permission to open it".to_owned(),
        _ => error.to_string(),
    }
}
