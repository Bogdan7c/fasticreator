//! Сторона того, кто просит: запускает помощника и ведёт его до конца.
use super::{HELPER_FLAG, task::CacheTask};
use crate::{
    cache_folder::share_cache_home,
    helper_channel::{HelperFailure, HelperMessage, Skipped, to_line},
    helpers::{Alone, Nurse, Running},
    journal::{self, HelperIs},
};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Write},
    process::{ChildStdin, ChildStdout, Command, Stdio},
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

/// Что помощнику делать дальше.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Go,
    /// Подождать: видеокарта нужна тому, что важнее.
    Hold,
    /// Больше не нужен или мешает: пусть выходит.
    Leave,
}

/// Кто заводит помощника, ждёт его и решает, работать ли ему дальше.
pub trait Minder {
    fn nurse(&self) -> &dyn Nurse;

    /// Спрашивают много раз в секунду, пока помощник жив: это и шаг ожидания.
    fn wish(&self) -> Wish;

    /// Помощник уже стоит. Здесь можно и уснуть, пока ему не станет пора дальше.
    fn rests(&self) {}
}

/// Чего хочет просивший, когда ждёт он сам, без ряда. Менять можно из любого потока.
#[derive(Default)]
pub struct Control {
    pub(crate) cancel: AtomicBool,
    /// Подождать: видеокарта нужна тому, что важнее.
    pub(crate) hold: AtomicBool,
}

impl Nurse for Control {
    fn start(&self, command: &mut Command) -> std::io::Result<Box<dyn Running>> {
        Alone::default().start(command)
    }

    fn keeps_waiting(&self) -> bool {
        !self.cancel.load(Ordering::Relaxed)
    }
}

impl Minder for Control {
    fn nurse(&self) -> &dyn Nurse {
        self
    }

    fn wish(&self) -> Wish {
        if !self.keeps_waiting() {
            Wish::Leave
        } else if self.hold.load(Ordering::Relaxed) {
            Wish::Hold
        } else {
            Wish::Go
        }
    }
}

/// Почему работа не доделана.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    Cancelled,
    /// Помощник справился, но писать было нечего.
    Skipped(Skipped),
    /// Помощник не завёлся: о самом деле это ничего не говорит.
    NotStarted(String),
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
    minder: &dyn Minder,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Stop> {
    let arguments = [HELPER_FLAG.into()];
    make_with(THIS_PROGRAM.into(), &arguments, task, minder, progress)
}

fn make_with(
    program: OsString,
    arguments: &[OsString],
    task: &CacheTask,
    minder: &dyn Minder,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Stop> {
    let story = journal::helper(journal::Helper::CacheMaking);
    let made = run(program, arguments, task, minder, progress);
    story.is_over(match &made {
        Ok(()) | Err(Stop::Skipped(_)) => HelperIs::Done,
        Err(Stop::Cancelled) => HelperIs::Cancelled,
        Err(Stop::Failed(_) | Stop::NotStarted(_)) => HelperIs::Failed,
    });
    made
}

fn run(
    program: OsString,
    arguments: &[OsString],
    task: &CacheTask,
    minder: &dyn Minder,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Stop> {
    let task = to_line(task)?;
    let cannot_start = |error: std::io::Error| Stop::NotStarted(error.to_string());
    let mut command = Command::new(program);
    share_cache_home(&mut command)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // Жалобы драйвера остаются в терминале редактора.
        .stderr(Stdio::inherit());
    // Брошенного помощника убивает и дожидается тот, кто его завёл.
    let mut helper = minder.nurse().start(&mut command).map_err(cannot_start)?;
    let (Some(mut input), Some(output)) = (helper.take_input(), helper.take_output()) else {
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
    let outcome = follow(&messages, input, minder, progress);
    // Следующая работа начнётся, только когда этот процесс отпустит видеокарту.
    if let Err(error) = leave(&mut *helper, minder.nurse()) {
        eprintln!("cache: не узнать, вышел ли помощник: {error}");
    }
    outcome
}

/// Ждёт, пока помощник выйдет сам. Зависшего останавливает тот, кто его завёл: сразу после этого помощника бросают.
fn leave(helper: &mut dyn Running, nurse: &dyn Nurse) -> std::io::Result<()> {
    let deadline = Instant::now() + CANCEL_PATIENCE;
    while !helper.is_over()? && Instant::now() < deadline {
        // Ждать велят или нет, а процесс ещё жив, и это тоже шаг.
        nurse.keeps_waiting();
        std::thread::sleep(CHECK_INTERVAL);
    }
    Ok(())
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
    minder: &dyn Minder,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Stop> {
    let mut input = Some(input);
    let mut is_held = false;
    let mut deadline = Instant::now() + SILENCE_PATIENCE;
    loop {
        let wish = minder.wish();
        if wish == Wish::Leave && input.take().is_some() {
            deadline = Instant::now() + CANCEL_PATIENCE;
        }
        let wants_hold = wish == Wish::Hold;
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
        if is_held && input.is_some() {
            minder.rests();
        }
        match messages.recv_timeout(CHECK_INTERVAL) {
            Ok(HelperMessage::Progress(done)) => {
                progress(done as f32);
                if input.is_some() {
                    deadline = Instant::now() + SILENCE_PATIENCE;
                }
            }
            // Так говорит только экспорт.
            Ok(HelperMessage::Draft(_) | HelperMessage::Unimproved(_)) => {}
            Ok(HelperMessage::Finished) => return Ok(()),
            Ok(HelperMessage::Skipped(why)) => return Err(Stop::Skipped(why)),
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
