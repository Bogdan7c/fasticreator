//! Входные файлы проекта в отчёте: вместо содержимого — ссылки и, отдельно от них, отпечатки.
use document::{model::project::Project, project_file::FilePrint};
use recorder::{Cancel, Links, open_regular};
use serde::Serialize;
use std::{
    fs::Metadata,
    io::{self, Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Столько читают в начале, в середине и в конце файла. Не настройка: по отпечатку файлы сравнивают между собой, и считать его
/// все обязаны одинаково. Целиком большой файл читался бы минутами.
const PIECE: u64 = 256 << 10;
/// Как часто, дожидаясь диска, смотрят, не передумал ли человек. Не настройка: на глаз это «сразу».
const GLANCE: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Lies {
    Here,
    /// Файла нет на месте.
    Missing,
    /// Файл есть, а прочитать его нельзя.
    NoAccess,
    /// У источника нет пути.
    NeverLinked,
    /// Диск не ответил в срок: есть ли там файл, неизвестно.
    NotInTime,
}

/// Одна ссылка. Имени и пути здесь нет.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct InputLink {
    pub id: u64,
    pub kind: String,
    pub duration_ticks: i64,
    pub state: Lies,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extension: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Отпечаток лежит в отчёте отдельно ([`InputPrint`]).
    #[serde(skip)]
    pub print: Option<String>,
    /// Файл записали уже после беды: тогда он был другим.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub changed_since: bool,
}

/// Отпечаток того же файла. Отдельно, потому что по нему файл узнает всякий, у кого есть такой же: программе его не отдают.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct InputPrint<'a> {
    pub id: u64,
    /// SHA-256 длины и трёх кусков: начала, середины и конца.
    pub sha256_of_ends: &'a str,
}

/// Отпечатки тех файлов, которые удалось прочесть.
pub(super) fn prints(links: &[InputLink]) -> Vec<InputPrint<'_>> {
    let read = links.iter().filter_map(|link| {
        Some(InputPrint {
            id: link.id,
            sha256_of_ends: link.print.as_deref()?,
        })
    });
    read.collect()
}

/// Имя и место того же файла: отдельно, потому что без согласия человека их не отдают.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct InputName {
    pub id: u64,
    pub name: String,
    pub path: Option<String>,
}

/// Сколько ждать диск и когда бросить.
#[derive(Clone)]
pub(super) struct Patience {
    /// На один файл: читают его начало, середину и конец.
    pub within: Duration,
    pub cancel: Cancel,
}

type Seen = io::Result<(Metadata, String)>;

/// Смотрит на файлы проекта. `happened` — миг беды. Передумали — отдаёт то, что успел.
pub(super) fn links(
    project: &Project,
    happened: SystemTime,
    patience: &Patience,
) -> Vec<InputLink> {
    links_by(look, project, happened, patience)
}

fn links_by(
    look: impl Fn(&Path) -> Seen + Send + 'static,
    project: &Project,
    happened: SystemTime,
    patience: &Patience,
) -> Vec<InputLink> {
    let sources = project.media_sources();
    let paths = sources.iter().filter_map(|source| source.asset_path());
    let mut looking = Looking::at(paths.map(PathBuf::from).collect(), look, patience);
    let each = sources.iter().map_while(|source| {
        let path = source.asset_path().map(Path::new);
        let (state, seen) = match path.map(|_| looking.next()) {
            None if patience.cancel.is_cancelled() => return None,
            None => (Lies::NeverLinked, None),
            Some(Answer::Cancelled) => return None,
            Some(Answer::NotInTime) => (Lies::NotInTime, None),
            Some(Answer::Seen(Ok(seen))) => (Lies::Here, Some(seen)),
            Some(Answer::Seen(Err(error))) if error.kind() == io::ErrorKind::NotFound => {
                (Lies::Missing, None)
            }
            Some(Answer::Seen(Err(_))) => (Lies::NoAccess, None),
        };
        Some(InputLink {
            id: source.id().value(),
            kind: format!("{:?}", source.kind()).to_lowercase(),
            duration_ticks: source.duration().ticks(),
            state,
            extension: path.and_then(extension_of),
            bytes: seen.as_ref().map(|(file, _)| file.len()),
            changed_since: seen.as_ref().is_some_and(|(file, _)| {
                let written = file.modified().unwrap_or(UNIX_EPOCH);
                written > happened
            }),
            print: seen.map(|(_, print)| print),
        })
    });
    each.collect()
}

enum Answer {
    Seen(Seen),
    NotInTime,
    Cancelled,
}

/// Чтение в своём потоке. Застрявшее на диске не прервать, а ответить можно и без него: брошенный поток кончится, как только диск
/// ответит.
struct Looking {
    /// `None` — один раз не дождались. Дальше не спрашивают: опоздавший ответ достался бы другому файлу.
    answers: Option<Receiver<Seen>>,
    /// Когда пришёл прошлый ответ. Срок считают от него: много файлов читают долго, но не молча.
    heard: Instant,
    patience: Patience,
}

impl Looking {
    fn at(
        paths: Vec<PathBuf>,
        look: impl Fn(&Path) -> Seen + Send + 'static,
        patience: &Patience,
    ) -> Self {
        let (tell, answers) = mpsc::channel();
        let started = thread::Builder::new()
            .name("report-inputs".to_owned())
            .spawn(move || {
                for path in paths {
                    // Ответа уже не ждут — читать дальше незачем.
                    if tell.send(look(&path)).is_err() {
                        return;
                    }
                }
            });
        if let Err(error) = started {
            // Ответов не будет, и каждый файл выйдет нечитаемым.
            eprintln!("black box: исходные файлы не прочитать: {error}");
        }
        Self {
            answers: Some(answers),
            heard: Instant::now(),
            patience: patience.clone(),
        }
    }

    fn next(&mut self) -> Answer {
        while !self.patience.cancel.is_cancelled() {
            let Some(answers) = &self.answers else {
                return Answer::NotInTime;
            };
            let left = self.patience.within.saturating_sub(self.heard.elapsed());
            match answers.recv_timeout(left.min(GLANCE)) {
                Ok(seen) => {
                    self.heard = Instant::now();
                    return Answer::Seen(seen);
                }
                Err(RecvTimeoutError::Timeout) if left.is_zero() => self.answers = None,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Answer::Seen(Err(io::Error::other("читавший поток упал")));
                }
            }
        }
        Answer::Cancelled
    }
}

pub(super) fn names(project: &Project) -> Vec<InputName> {
    let sources = project.media_sources();
    let names = sources.iter().map(|source| InputName {
        id: source.id().value(),
        name: source.name().to_owned(),
        path: source.asset_path().map(str::to_owned),
    });
    names.collect()
}

/// Расширение говорит о виде файла, а не о человеке, пока оно похоже на расширение.
fn extension_of(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?;
    let is_usual = extension.len() <= 5 && extension.chars().all(|own| own.is_ascii_alphanumeric());
    is_usual.then(|| extension.to_lowercase())
}

fn look(path: &Path) -> Seen {
    // Под именем исходника могли оставить канал или устройство: читать из них нечего, а ждать пришлось бы вечно.
    let mut file = open_regular(path, Links::Follow)?;
    let about = file.metadata()?;
    let length = about.len();
    let mut read = length.to_le_bytes().to_vec();
    let mut places = vec![
        0,
        (length / 2).saturating_sub(PIECE / 2),
        length.saturating_sub(PIECE),
    ];
    places.dedup();
    for place in places {
        file.seek(SeekFrom::Start(place))?;
        (&mut file).take(PIECE).read_to_end(&mut read)?;
    }
    Ok((about, FilePrint::of(&read).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{
            media::{MediaKind, MediaSourceSpec, MediaStreams},
            time::Time,
        },
        test_support::{DirectEdits as _, TempDir},
    };
    use std::fs;

    #[test]
    fn a_print_changes_with_the_length_and_with_either_end() {
        let folder = TempDir::new("inputs");
        let path = folder.path().join("own.bin");
        let print = |content: &[u8]| {
            fs::write(&path, content).unwrap();
            look(&path).unwrap().1
        };
        let mut long = vec![7_u8; 3 * PIECE as usize];
        let first = print(&long);
        assert_eq!(first.len(), 64);
        assert_eq!(first, print(&long));
        *long.last_mut().unwrap() = 8;
        assert_ne!(first, print(&long));
        long.push(8);
        let longer = print(&long);
        long[0] = 1;
        assert_ne!(longer, print(&long));
        assert_ne!(print(b""), print(b"1"));
    }

    fn film(names: &[&str]) -> Project {
        let mut project = Project::new(Default::default());
        for name in names {
            let length = Time::try_from_secs_f64(9.0).unwrap();
            let streams = MediaStreams::only(MediaKind::Video);
            let spec = MediaSourceSpec::new(name, streams, length);
            project.add_source(spec.with_path(name)).unwrap();
        }
        project
    }

    fn states(links: &[InputLink]) -> Vec<Lies> {
        links.iter().map(|link| link.state).collect()
    }

    /// Просит ссылки на три файла, второй из которых не отвечает, пока идёт проверка. Не ответили и просившему — упадёт она, а не встанет.
    fn asked_of_a_silent_disk(within: Duration, cancel: &Cancel) -> Vec<Lies> {
        let (release, silence) = mpsc::channel::<()>();
        let look = move |path: &Path| {
            if path == Path::new("/silent") {
                // Ответ придёт, когда проверка кончится.
                let _ = silence.recv();
            }
            Err(io::ErrorKind::NotFound.into())
        };
        let patience = Patience {
            within,
            cancel: cancel.clone(),
        };
        let (answer, answered) = mpsc::channel();
        thread::spawn(move || {
            let project = film(&["/quick", "/silent", "/later"]);
            let links = links_by(look, &project, UNIX_EPOCH, &patience);
            // Проверка могла уже и не ждать.
            let _ = answer.send(states(&links));
        });
        let states = answered.recv_timeout(Duration::from_secs(20));
        drop(release);
        states.expect("ждут дольше, чем разрешили")
    }

    /// Диск замолчал на втором файле. Прочитанное до него в отчёте есть, об остальном честно сказано, что ответа не дождались. Передумали —
    /// не ждут и срока.
    #[test]
    fn a_silent_disk_is_not_waited_for_longer_than_allowed() {
        let states = asked_of_a_silent_disk(Duration::from_millis(200), &Cancel::new());
        assert_eq!(states, [Lies::Missing, Lies::NotInTime, Lies::NotInTime]);

        let cancel = Cancel::new();
        let of_the_person = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            of_the_person.cancel();
        });
        let states = asked_of_a_silent_disk(Duration::from_secs(3600), &cancel);
        assert_eq!(states, [Lies::Missing]);
    }

    #[test]
    fn a_strange_extension_is_not_told() {
        let told = |path: &str| extension_of(Path::new(path));
        assert_eq!(told("/a/b.MP4").as_deref(), Some("mp4"));
        assert_eq!(told("/a/b.my secret"), None);
        assert_eq!(told("/a/b"), None);
    }
}
