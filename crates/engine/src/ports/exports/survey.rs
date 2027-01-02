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
        say.send(Said::Reading(path.to_owned()))
            .map_err(|_| None)?;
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
