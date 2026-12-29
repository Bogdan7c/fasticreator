//! Поток, который читает файлы проекта и замечает, что они изменились: рисунки SVG, таблицы.
//!
//! Файлы обходят по времени, а не по событиям файловой системы: их единицы, а обход одинаково работает на
//! сетевых дисках и когда программа подменяет файл целиком.
use media_engine::playback::Wake;
use std::{
    collections::HashMap,
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::{Duration, SystemTime},
};

/// Крупнее файл не читают: он целиком лёг бы в память. Не настройка, а предохранитель от случайно выбранной
/// выгрузки или видео с чужим расширением.
const MOST_BYTES: u64 = 64 * 1024 * 1024;

/// Что прочитали или почему не вышло. Слова — для человека.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FileNews<T, Asked> {
    pub(crate) path: PathBuf,
    pub(crate) wanted: Wanted<Asked>,
    pub(crate) content: Result<T, String>,
}

/// Зачем файл читали.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wanted<Asked> {
    /// Его просили прочитать. Чего от него ждут, помнит просивший: пока файл читали, на экране могло стать другое.
    Import(Asked),
    /// Он уже в проекте, и за ним следят.
    Watched,
}

enum Order<Asked> {
    Import(PathBuf, Asked),
    /// Файлы, за которыми следить с этого мига.
    Watch(Vec<PathBuf>),
    /// Открыли другой проект: всё известное о файлах забыто, и дальше новости относятся к этой очереди.
    Forget(ProjectTurn),
}

/// Который по счёту проект открыт. Файл читают в другом потоке, и прочитанное могло прийти уже после смены проекта.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ProjectTurn(u64);

pub(crate) struct FileWatch<T, Asked> {
    orders: Sender<Order<Asked>>,
    news: Receiver<(ProjectTurn, FileNews<T, Asked>)>,
    /// За чем поток следит сейчас.
    watched: Vec<PathBuf>,
    turn: ProjectTurn,
}

impl<T: Send + 'static, Asked: Send + 'static> FileWatch<T, Asked> {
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
                let mut turn = ProjectTurn::default();
                let read = |path: PathBuf, wanted: Wanted<Asked>| {
                    let content = read_whole(&path);
                    let content = content.and_then(|content| read(&path, &content));
                    FileNews {
                        path,
                        wanted,
                        content,
                    }
                };
                loop {
                    let fresh = match inbox.recv_timeout(every) {
                        Ok(Order::Import(path, asked)) => vec![read(path, Wanted::Import(asked))],
                        Ok(Order::Watch(paths)) => {
                            watched.keep(paths);
                            watched.look(&read)
                        }
                        Ok(Order::Forget(next)) => {
                            turn = next;
                            watched = Watched::default();
                            Vec::new()
                        }
                        Err(RecvTimeoutError::Timeout) => watched.look(&read),
                        Err(RecvTimeoutError::Disconnected) => return,
                    };
                    for news in fresh {
                        if outbox.send((turn, news)).is_err() {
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
            turn: ProjectTurn::default(),
        })
    }

    /// Открыли другой проект. Файлы, о которых просили прежний, к нему не относятся, даже если их ещё читают, а файл, за которым
    /// следят оба, читается заново.
    pub(crate) fn forget_project(&mut self) {
        self.turn = ProjectTurn(self.turn.0 + 1);
        self.watched.clear();
        // Поток погиб — новостей не будет и так; о самой беде скажет следующая просьба прочитать файл.
        let _ = self.orders.send(Order::Forget(self.turn));
    }

    /// `false` — поток погиб, и читать некому.
    pub(crate) fn import(&self, path: PathBuf, asked: Asked) -> bool {
        self.orders.send(Order::Import(path, asked)).is_ok()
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

    pub(crate) fn news(&self) -> Option<FileNews<T, Asked>> {
        let mut fresh = self.news.try_iter();
        let own = fresh.find(|(turn, _)| *turn == self.turn);
        own.map(|(_, news)| news)
    }
}

fn read_whole(path: &Path) -> Result<Vec<u8>, String> {
    let words = |error: io::Error| plain_words(&error);
    let file = fs::File::open(path).map_err(words)?;
    // Папка или устройство с именем таблицы: читать устройство можно без конца.
    if !file.metadata().map_err(words)?.is_file() {
        return Err("it is not a file".to_owned());
    }
    let mut content = Vec::new();
    // Байт сверх предела отличает файл ровно в предел от того, что больше: пока его читают, он растёт.
    let mut limited = file.take(MOST_BYTES + 1);
    limited.read_to_end(&mut content).map_err(words)?;
    if content.len() as u64 > MOST_BYTES {
        let most = MOST_BYTES / (1024 * 1024);
        return Err(format!("it is larger than {most} MB"));
    }
    Ok(content)
}

/// Размер и время правки файла. `None` — файла нет.
type Stamp = Option<(u64, Option<SystemTime>)>;

fn stamp_of(path: &Path) -> Stamp {
    let facts = fs::metadata(path).ok()?;
    Some((facts.len(), facts.modified().ok()))
}

/// Что известно о файле, за которым следят.
#[derive(Clone, Copy, Default)]
struct Known {
    /// Приметы при последнем чтении. `None` — ещё не читали.
    read: Option<Stamp>,
    /// Приметы, замеченные в прошлый обход: файл сменился, но, может быть, его ещё пишут.
    seen: Option<Stamp>,
}

#[derive(Default)]
struct Watched(HashMap<PathBuf, Known>);

impl Watched {
    fn keep(&mut self, paths: Vec<PathBuf>) {
        let mut before = std::mem::take(&mut self.0);
        let kept = paths.into_iter().map(|path| {
            let known = before.remove(&path).unwrap_or_default();
            (path, known)
        });
        self.0 = kept.collect();
    }

    /// Читает всё, что изменилось с прошлого раза и перестало меняться. Программы пишут файл не мигом, и половина
    /// таблицы выглядела бы как исчезнувшие строки.
    fn look<T, Asked>(
        &mut self,
        read: &impl Fn(PathBuf, Wanted<Asked>) -> FileNews<T, Asked>,
    ) -> Vec<FileNews<T, Asked>> {
        let mut fresh = Vec::new();
        for (path, known) in &mut self.0 {
            let now = stamp_of(path);
            let is_settled = known.read.is_none() || known.seen == Some(now);
            known.seen = Some(now);
            if known.read == Some(now) || !is_settled {
                continue;
            }
            let news = read(path.clone(), Wanted::Watched);
            // Файл дописали, пока его читали: прочитанному веры нет, посмотрим в следующий раз.
            if stamp_of(path) == now {
                known.read = Some(now);
                fresh.push(news);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn look(watched: &mut Watched) -> Vec<Result<String, String>> {
        let read = |path: PathBuf, wanted: Wanted<()>| FileNews {
            content: read_whole(&path).map(|bytes| String::from_utf8(bytes).unwrap()),
            path,
            wanted,
        };
        let fresh = watched.look(&read).into_iter();
        fresh.map(|news| news.content).collect()
    }

    #[test]
    fn a_file_is_read_only_when_it_stops_changing() {
        let folder = TempDir::new("watch");
        let file = folder.file("cities.csv");
        fs::write(&file, "one").unwrap();
        let mut watched = Watched::default();
        watched.keep(vec![file.clone()]);
        assert_eq!(
            look(&mut watched),
            [Ok("one".to_owned())],
            "первый раз — сразу"
        );
        assert!(look(&mut watched).is_empty());
        for half in ["", "one, tw", "one, two, th"] {
            fs::write(&file, half).unwrap();
            assert!(look(&mut watched).is_empty(), "ещё пишут: {half:?}");
        }
        assert_eq!(look(&mut watched), [Ok("one, two, th".to_owned())]);
        // Пропал насовсем — об этом говорят, но не с первого взгляда: его могли просто подменять.
        fs::remove_file(&file).unwrap();
        assert!(look(&mut watched).is_empty());
        assert!(look(&mut watched)[0].is_err());
    }

    #[test]
    fn what_is_not_a_plain_file_is_refused() {
        let folder = TempDir::new("watch-odd");
        assert!(read_whole(folder.path()).is_err());
        let huge = folder.file("huge.csv");
        // Дырявый файл: на диске места не занимает.
        fs::File::create(&huge)
            .unwrap()
            .set_len(MOST_BYTES + 1)
            .unwrap();
        assert!(read_whole(&huge).unwrap_err().contains("larger"));
    }
}
