//! Файлы, в которых работа копии могла уже лежать. Диски у них разные, и любой мог зависнуть, поэтому каждый спрашивают в своём потоке, а «не ответил» — это отдельный ответ.
use crate::{
    project_file::{FileSays, WorkMark, file_says},
    terminal::say,
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::channel,
    time::{Duration, Instant},
};

/// Отвечает один раз и обязательно: упал тот, кто читал, или вовсе не начал — файл остался непрочитанным.
struct Answers<Tell: FnOnce(FileSays)>(Option<Tell>);

impl<Tell: FnOnce(FileSays)> Answers<Tell> {
    fn tells(mut self, says: FileSays) {
        if let Some(tell) = self.0.take() {
            tell(says);
        }
    }
}

impl<Tell: FnOnce(FileSays)> Drop for Answers<Tell> {
    fn drop(&mut self) {
        if let Some(tell) = self.0.take() {
            tell(FileSays::Unread);
        }
    }
}

/// Спрашивает файл, лежит ли в нём вся работа до `mark`. Ответит он, когда ответит диск.
pub(super) fn ask(file: PathBuf, mark: WorkMark, tell: impl FnOnce(FileSays) + Send + 'static) {
    let answers = Answers(Some(tell));
    let asking = std::thread::Builder::new()
        .name("copies-search".to_owned())
        .spawn(move || answers.tells(file_says(&file, &mark)));
    if let Err(error) = asking {
        say(format_args!("A file was not asked about a copy: {error}"));
    }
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
