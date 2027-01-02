//! Сверка места видео и исходников на диске. Идёт в своём потоке и со сроком: исходник на сетевом диске, который перестал
//! отвечать, не держит ни поток экспорта, ни следующие видео, ни закрытие редактора.
use crate::export::ExportValidationError;
use media_engine::export::FileId;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// Куда ведёт путь на диске. В программе это [`FileId::followed`]; проверки подставляют диск, который молчит.
pub type Follow = Arc<dyn Fn(&Path) -> io::Result<Option<FileId>> + Send + Sync>;

/// Сверка самой папки и имени в ней: ходит на диск, поэтому идёт в том же потоке, что и остальное.
pub(super) type PlaceCheck = Box<dyn FnOnce() -> Result<(), ExportValidationError> + Send>;

/// Сколько раз перечитывают, пока два чтения подряд не сойдутся. Не настройка: это защита от файлов, которые меняют без конца,
/// и выбирать человеку тут нечего.
const ROUNDS_AT_MOST: usize = 4;

/// Что показал диск.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Ни один исходник на месте видео не лежит — или там и лежать нечему.
    Free,
    Refused(ExportValidationError),
    /// Этот путь так и не прочитался: молчит, отказал или всё меняется под рукой. Это «не знаю», а не «не исходник».
    Unknown(PathBuf),
}

enum Said {
    /// Взялись читать этот путь: замолчит диск — назовут его.
    Reading(PathBuf),
    Over(Verdict),
}

/// Идущая сверка. Её опрашивают, а не ждут: бросить можно в любой миг, и застрявший на диске поток кончится сам, когда диск
/// ответит.
pub(super) struct Survey {
    answers: Receiver<Said>,
    /// Что читают сейчас.
    reading: PathBuf,
    /// Когда сверка прошлый раз подала голос. Срок считают от него: много файлов читают долго, но не молча.
    heard: Instant,
}

impl Survey {
    /// `sources` — пути исходников, как они записаны в проекте.
    pub(super) fn start(
        follow: Follow,
        place: Option<PlaceCheck>,
        output: PathBuf,
        sources: Vec<PathBuf>,
    ) -> Self {
        let (say, answers) = channel();
        let reading = output.clone();
        let started = thread::Builder::new()
            .name("export-survey".to_owned())
            .spawn(move || {
                let verdict = match place.map(|check| check()) {
                    Some(Err(error)) => Some(Verdict::Refused(error)),
                    Some(Ok(())) | None => look_over(&follow, &output, &sources, &say),
                };
                if let Some(verdict) = verdict {
                    // Ответа уже не ждут — и говорить некому.
                    let _ = say.send(Said::Over(verdict));
                }
            });
        if let Err(error) = started {
            // Ответов не будет, и место выйдет неизвестным.
            eprintln!("export: исходники не сверить: {error}");
        }
        Self {
            answers,
            reading,
            heard: Instant::now(),
        }
    }

    /// `None` — ещё читают. `within` — сколько один путь может молчать.
    pub(super) fn poll(&mut self, within: Duration) -> Option<Verdict> {
        loop {
            match self.answers.try_recv() {
                Ok(Said::Reading(path)) => {
                    self.reading = path;
                    self.heard = Instant::now();
                }
                Ok(Said::Over(verdict)) => return Some(verdict),
                Err(TryRecvError::Disconnected) => {
                    return Some(Verdict::Unknown(self.reading.clone()));
                }
                Err(TryRecvError::Empty) => {
                    let is_silent = self.heard.elapsed() >= within;
                    return is_silent.then(|| Verdict::Unknown(self.reading.clone()));
                }
            }
        }
    }
}

/// Читает, на чём лежат исходники и место видео, пока два чтения подряд не скажут одно: ссылку могли перевести, пока читали
/// следующую. `None` — ответа уже не ждут.
fn look_over(
    follow: &Follow,
    output: &Path,
    sources: &[PathBuf],
    say: &Sender<Said>,
) -> Option<Verdict> {
    let read = |path: &Path| -> Result<Option<FileId>, Option<Verdict>> {
        say.send(Said::Reading(path.to_owned())).map_err(|_| None)?;
        follow(path).map_err(|_| Some(Verdict::Unknown(path.to_owned())))
    };
    let judge = || -> Result<Verdict, Option<Verdict>> {
        // На месте пусто — заменять нечего, и исходники читать незачем.
        if read(output)?.is_none() {
            return Ok(Verdict::Free);
        }
        let mut former = None;
        for _ in 0..ROUNDS_AT_MOST {
            let seen: Result<Vec<_>, _> = sources.iter().map(|source| read(source)).collect();
            // Место читают последним: слово дают по тому, что на нём лежит сейчас.
            let now = (seen?, read(output)?);
            if former.as_ref() == Some(&now) {
                let (seen, target) = now;
                let is_source = target.is_some_and(|target| seen.contains(&Some(target)));
                return Ok(if is_source {
                    Verdict::Refused(ExportValidationError::WouldReplaceSource)
                } else {
                    Verdict::Free
                });
            }
            former = Some(now);
        }
        Ok(Verdict::Unknown(output.to_owned()))
    };
    match judge() {
        Ok(verdict) => Some(verdict),
        Err(verdict) => verdict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::{fs, sync::Mutex};

    /// Столько ждут молчащий путь в проверках.
    const HASTY: Duration = Duration::from_millis(100);
    /// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
    const PATIENCE: Duration = Duration::from_secs(60);

    fn real() -> Follow {
        Arc::new(FileId::followed)
    }

    /// Диск, на котором один путь не отвечает никогда, а остальные — как есть.
    fn silent_at(silent: PathBuf) -> Follow {
        Arc::new(move |path| {
            if path == silent {
                loop {
                    thread::park();
                }
            }
            FileId::followed(path)
        })
    }

    fn verdict(follow: Follow, within: Duration, output: &Path, sources: &[&Path]) -> Verdict {
        let sources = sources.iter().map(|path| path.to_path_buf()).collect();
        let mut survey = Survey::start(follow, None, output.to_owned(), sources);
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(verdict) = survey.poll(within) {
                return verdict;
            }
            assert!(Instant::now() < deadline, "сверка не кончилась");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn file(folder: &TempDir, name: &str) -> PathBuf {
        let path = folder.path().join(name);
        fs::write(&path, name).unwrap();
        path
    }

    const SOURCE: Verdict = Verdict::Refused(ExportValidationError::WouldReplaceSource);

    #[test]
    fn a_source_under_another_name_is_still_a_source() {
        let folder = TempDir::new("survey-names");
        let (film, other) = (file(&folder, "film.mp4"), file(&folder, "other.mp4"));
        let hard = folder.path().join("hard.mp4");
        fs::hard_link(&film, &hard).unwrap();
        assert_eq!(verdict(real(), PATIENCE, &film, &[&other]), Verdict::Free);
        assert_eq!(verdict(real(), PATIENCE, &film, &[&other, &hard]), SOURCE);
        // Исходника на месте нет: это не он, и замене он не мешает.
        let gone = folder.path().join("gone.mp4");
        assert_eq!(verdict(real(), PATIENCE, &film, &[&gone]), Verdict::Free);
    }

    /// Ссылку уже прочитанного исходника перевели на место видео, пока читали следующий. Одно чтение этого не заметило бы.
    #[cfg(unix)]
    #[test]
    fn a_link_moved_while_the_next_source_was_read_is_noticed() {
        let folder = TempDir::new("survey-link");
        let film = file(&folder, "film.mp4");
        let (first, next) = (file(&folder, "first.mp4"), file(&folder, "next.mp4"));
        let link = folder.path().join("source.mp4");
        std::os::unix::fs::symlink(&first, &link).unwrap();
        let (slow, link_moved, target) = (next.clone(), link.clone(), film.clone());
        let is_moved = Mutex::new(false);
        let follow: Follow = Arc::new(move |path| {
            let mut is_moved = is_moved.lock().unwrap();
            if path == slow && !*is_moved {
                fs::remove_file(&link_moved)?;
                std::os::unix::fs::symlink(&target, &link_moved)?;
                *is_moved = true;
            }
            FileId::followed(path)
        });
        assert_eq!(verdict(follow, PATIENCE, &film, &[&link, &next]), SOURCE);
    }

    #[test]
    fn a_path_that_does_not_answer_or_refuses_is_unknown() {
        let folder = TempDir::new("survey-silent");
        let (film, source) = (file(&folder, "film.mp4"), file(&folder, "source.mp4"));
        let unknown = Verdict::Unknown(source.clone());
        let silent = silent_at(source.clone());
        assert_eq!(verdict(silent, HASTY, &film, &[&source]), unknown);
        let denied = source.clone();
        let refuses: Follow = Arc::new(move |path| match path == denied {
            true => Err(io::ErrorKind::PermissionDenied.into()),
            false => FileId::followed(path),
        });
        assert_eq!(verdict(refuses, PATIENCE, &film, &[&source]), unknown);
        // На месте видео пусто — заменять нечего, и молчащий исходник не читают вовсе.
        let new = folder.path().join("new.mp4");
        let silent = silent_at(source.clone());
        assert_eq!(verdict(silent, PATIENCE, &new, &[&source]), Verdict::Free);
        // Молчит само место видео.
        let silent = silent_at(film.clone());
        let unknown = Verdict::Unknown(film.clone());
        assert_eq!(verdict(silent, HASTY, &film, &[&source]), unknown);
    }

    /// Что меняется под рукой без конца, тому веры нет.
    #[test]
    fn a_disk_that_never_says_the_same_twice_is_unknown() {
        let folder = TempDir::new("survey-restless");
        let film = file(&folder, "film.mp4");
        let (one, two) = (file(&folder, "one.mp4"), file(&folder, "two.mp4"));
        let (asked, source, other) = (Mutex::new(0_u32), one.clone(), two);
        let follow: Follow = Arc::new(move |path| {
            if path != source {
                return FileId::followed(path);
            }
            let mut asked = asked.lock().unwrap();
            *asked += 1;
            FileId::followed(if *asked % 2 == 0 { &other } else { path })
        });
        let unknown = Verdict::Unknown(film.clone());
        assert_eq!(verdict(follow, PATIENCE, &film, &[&one]), unknown);
    }
}
