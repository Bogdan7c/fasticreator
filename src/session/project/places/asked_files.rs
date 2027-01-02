//! Файлы, в которых работа копии могла уже лежать. Диски у них разные, и любой мог зависнуть, поэтому каждый спрашивают в своём потоке, а «не ответил» — это отдельный ответ.
use crate::{
    project_file::{FileSays, LoadError, WorkMark, file_says, reads_whole},
    terminal::say,
};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::mpsc::channel,
    time::{Duration, Instant},
};

/// Отвечает один раз и обязательно: упал тот, кто читал, или вовсе не начал — ответ будет `otherwise`.
struct Answers<Says, Tell: FnOnce(Says)> {
    tell: Option<(Tell, Says)>,
}

impl<Says, Tell: FnOnce(Says)> Answers<Says, Tell> {
    fn tells(mut self, says: Says) {
        if let Some((tell, _)) = self.tell.take() {
            tell(says);
        }
    }
}

impl<Says, Tell: FnOnce(Says)> Drop for Answers<Says, Tell> {
    fn drop(&mut self) {
        if let Some((tell, otherwise)) = self.tell.take() {
            tell(otherwise);
        }
    }
}

/// Читает в своём потоке и отвечает, когда ответит диск.
fn ask_aside<Says: Send + 'static>(
    read: impl FnOnce() -> Says + Send + 'static,
    otherwise: Says,
    tell: impl FnOnce(Says) + Send + 'static,
) {
    let answers = Answers {
        tell: Some((tell, otherwise)),
    };
    let asking = std::thread::Builder::new()
        .name("copies-search".to_owned())
        .spawn(move || answers.tells(read()));
    if let Err(error) = asking {
        say(format_args!("A file was not asked about a copy: {error}"));
    }
}

/// Спрашивает файл, лежит ли в нём вся работа до `mark`.
pub(super) fn ask(file: PathBuf, mark: WorkMark, tell: impl FnOnce(FileSays) + Send + 'static) {
    ask_aside(move || file_says(&file, &mark), FileSays::Unread, tell);
}

/// Цела ли копия до самого конца. По её началу этого не узнать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reads {
    Whole,
    /// Дальше начала она испорчена, или диск её не отдал.
    NotWhole,
    /// Её успели убрать.
    Gone,
}

pub(super) fn ask_to_the_end(copy: PathBuf, tell: impl FnOnce(Reads) + Send + 'static) {
    let read = move || match reads_whole(&copy) {
        Ok(()) => Reads::Whole,
        Err(LoadError::Read {
            kind: ErrorKind::NotFound,
            ..
        }) => Reads::Gone,
        Err(_) => Reads::NotWhole,
    };
    ask_aside(read, Reads::NotWhole, tell);
}

/// Есть ли среди файлов такой, о котором `check` говорит «да». Спрашивают их все разом и ждут не дольше `patience`: молчание — это «нет».
pub(super) fn any_file(
    files: impl IntoIterator<Item = PathBuf>,
    patience: Duration,
    check: impl Fn(&Path) -> bool + Clone + Send + 'static,
) -> bool {
    let (tell, told) = channel();
    for file in files {
        let (tell, check) = (tell.clone(), check.clone());
        let asking = std::thread::Builder::new()
            .name("copies-search".to_owned())
            .spawn(move || {
                // Ответа могли уже и не дождаться.
                let _ = tell.send(check(&file));
            });
        if let Err(error) = asking {
            say(format_args!("A file was not asked about a copy: {error}"));
        }
    }
    drop(tell);
    let until = Instant::now() + patience;
    let left = || until.saturating_duration_since(Instant::now());
    std::iter::from_fn(|| told.recv_timeout(left()).ok()).any(|is_there| is_there)
}
