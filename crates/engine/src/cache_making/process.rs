//! Сторона того, кто просит: запускает помощника и ведёт его до конца.
use super::{HELPER_FLAG, task::CacheTask};
use crate::{
    cache_folder::share_cache_home,
    helper_channel::{HelperFailure, HelperMessage, to_line},
    journal::{self, HelperIs},
};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::{Duration, Instant},
};

/// Своя же программа. Ссылка ядра верна, даже если файл программы заменили после запуска.
const THIS_PROGRAM: &str = "/proc/self/exe";
/// Как часто проверять, не изменились ли просьбы.
const CHECK_INTERVAL: Duration = Duration::from_millis(30);
/// Сколько ждать, что отменённый помощник выйдет сам. Зависшую видеокарту он не дождётся никогда.
const CANCEL_PATIENCE: Duration = Duration::from_secs(8);
/// Дольше исправный помощник не молчит: даже открытие длинного файла укладывается в секунды.
const SILENCE_PATIENCE: Duration = Duration::from_secs(60);

/// Просьба идущему помощнику: одно слово на строку.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Word {
    Hold,
    Go,
}

impl Word {
    const fn text(self) -> &'static str {
        match self {
            Self::Hold => "hold",
            Self::Go => "go",
        }
    }

    pub(super) fn of(text: &str) -> Option<Self> {
        [Self::Hold, Self::Go]
            .into_iter()
            .find(|word| word.text() == text)
    }
}

/// Чего хочет просивший. Менять можно из любого потока.
#[derive(Default)]
pub struct Control {
    pub(crate) cancel: AtomicBool,
    /// Подождать: видеокарта нужна тому, что важнее.
    pub(crate) hold: AtomicBool,
}

/// Почему работа не доделана.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    Cancelled,
    Failed(HelperFailure),
}

impl From<String> for Stop {
    fn from(reason: String) -> Self {
        Self::Failed(reason.into())
    }
}

/// Выполняет задание и возвращается, когда помощник отпустил видеокарту.
pub fn make(
    task: &CacheTask,
    control: &Control,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Stop> {
    let arguments = [HELPER_FLAG.into()];
    make_with(THIS_PROGRAM.into(), &arguments, task, control, progress)
}

fn make_with(
    program: OsString,
    arguments: &[OsString],
    task: &CacheTask,
    control: &Control,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Stop> {
    let story = journal::helper(journal::Helper::CacheMaking);
    let made = run(program, arguments, task, control, progress);
    story.is_over(match &made {
        Ok(()) => HelperIs::Done,
        Err(Stop::Cancelled) => HelperIs::Cancelled,
        Err(Stop::Failed(_)) => HelperIs::Failed,
    });
    made
}

fn run(
    program: OsString,
    arguments: &[OsString],
    task: &CacheTask,
    control: &Control,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Stop> {
    let task = to_line(task)?;
    let cannot_start = |error: std::io::Error| Stop::from(format!("Cannot start: {error}"));
    let child = share_cache_home(&mut Command::new(program))
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // Жалобы драйвера остаются в терминале редактора.
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(cannot_start)?;
    let mut helper = Helper(child);
    let (Some(mut input), Some(output)) = (helper.0.stdin.take(), helper.0.stdout.take()) else {
        return Err("Cannot talk to the helper.".to_owned().into());
    };
    if let Err(error) = input
        .write_all(task.as_bytes())
        .and_then(|()| input.flush())
    {
        // Причину назовёт его молчание: он умер раньше, чем дочитал задание.
        eprintln!("cache: задание не передано: {error}");
    }
    let messages = listen(output).map_err(cannot_start)?;
    let outcome = follow(&messages, input, control, progress);
    // Следующая работа начнётся, только когда этот процесс отпустит видеокарту.
    helper.leave().map_err(cannot_start)?;
    outcome
}

/// Помощник, которого не бросают работать без присмотра.
struct Helper(Child);

impl Helper {
    /// Ждёт выхода. Зависшего останавливает.
    fn leave(&mut self) -> std::io::Result<()> {
        let deadline = Instant::now() + CANCEL_PATIENCE;
        while self.0.try_wait()?.is_none() {
            if Instant::now() >= deadline {
                self.0.kill()?;
                self.0.wait()?;
                break;
            }
            std::thread::sleep(CHECK_INTERVAL);
        }
        Ok(())
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // Тому, кто уже вышел, это не повредит.
        if self
            .0
            .kill()
            .and_then(|()| self.0.wait().map(drop))
            .is_err()
        {
            eprintln!("cache: помощник не остановлен");
        }
    }
}

/// Читает сообщения своим потоком: чтение канала нельзя прервать, когда пора проверить просьбы.
fn listen(output: ChildStdout) -> std::io::Result<Receiver<HelperMessage>> {
    let (sender, messages) = channel();
    std::thread::Builder::new()
        .name("cache-listen".into())
        .spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                match serde_json::from_str(&line) {
                    Ok(message) => {
                        if sender.send(message).is_err() {
                            return;
                        }
                    }
                    // Системные библиотеки иногда печатают в stdout своё.
                    Err(_) => eprintln!("cache: {line}"),
                }
            }
        })?;
    Ok(messages)
}

fn follow(
    messages: &Receiver<HelperMessage>,
    input: ChildStdin,
    control: &Control,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Stop> {
    let mut input = Some(input);
    let mut is_held = false;
    let mut deadline = Instant::now() + SILENCE_PATIENCE;
    loop {
        if control.cancel.load(Ordering::Relaxed) && input.take().is_some() {
            deadline = Instant::now() + CANCEL_PATIENCE;
        }
        let wants_hold = control.hold.load(Ordering::Relaxed);
        if wants_hold != is_held
            && let Some(input) = &mut input
        {
            is_held = wants_hold;
            let word = if is_held { Word::Hold } else { Word::Go };
            if writeln!(input, "{}", word.text()).is_err() {
                // Канал закрыт с той стороны: сейчас придёт итог или кончатся сообщения.
                eprintln!("cache: помощник не слышит просьбу {word:?}");
            }
        }
        match messages.recv_timeout(CHECK_INTERVAL) {
            Ok(HelperMessage::Progress(done)) => {
                progress(done as f32);
                if input.is_some() {
                    deadline = Instant::now() + SILENCE_PATIENCE;
                }
            }
            // Временный файл есть только у экспорта.
            Ok(HelperMessage::Draft(_)) => {}
            Ok(HelperMessage::Finished) => return Ok(()),
            Ok(HelperMessage::Cancelled) => return Err(Stop::Cancelled),
            Ok(HelperMessage::Failed(reason)) => return Err(Stop::Failed(reason)),
            Err(RecvTimeoutError::Disconnected) if input.is_none() => return Err(Stop::Cancelled),
            Err(RecvTimeoutError::Disconnected) => {
                return Err("The helper stopped unexpectedly.".to_owned().into());
            }
            Err(RecvTimeoutError::Timeout) if is_held && input.is_some() => {
                // Молчит, потому что так попросили.
                deadline = Instant::now() + SILENCE_PATIENCE;
            }
            Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
            Err(RecvTimeoutError::Timeout) if input.is_none() => return Err(Stop::Cancelled),
            Err(RecvTimeoutError::Timeout) => {
                return Err("The helper does not answer.".to_owned().into());
            }
        }
    }
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
