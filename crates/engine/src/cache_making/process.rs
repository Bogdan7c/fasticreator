//! Сторона того, кто просит: запускает помощника и ведёт его до конца.
use super::{
    HELPER_FLAG,
    task::{CacheTask, FramesTask},
};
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
    let mut helper = Helper::default();
    let made = helper.make(task, minder, progress);
    helper.leaves(minder.nurse());
    made
}

/// Помощник одной работы, от дела к делу.
///
/// На каждое дело заводят новый процесс, и, доделав его, он уходит. Кроме одного случая: готовые кадры отрезка рисует один. Падение, которое он посчитал, нужно следующему куску с самого
/// начала, а второй кодер в том же процессе открывать нельзя. Поэтому такой помощник остаётся и ждёт следующего куска ([`is_resting`](Self::is_resting)) с открытым кодером: видеокарта
/// пока свободна, занята только её память.
///
/// Кодер всё это время у помощника. Брошенное значение убивает его: между делами он ничего не пишет.
pub struct Helper {
    program: OsString,
    arguments: Vec<OsString>,
    resting: Option<Resting>,
}

struct Resting {
    talk: Talk,
    /// Кусок, который он нарисовал последним. По нему видно, ляжет ли следующий на ту же катушку.
    drawn: FramesTask,
}

impl Default for Helper {
    fn default() -> Self {
        Self::run_by(THIS_PROGRAM.into(), vec![HELPER_FLAG.into()])
    }
}

impl Helper {
    /// Помощник, за которого отвечает вот эта программа.
    pub const fn run_by(program: OsString, arguments: Vec<OsString>) -> Self {
        Self {
            program,
            arguments,
            resting: None,
        }
    }

    /// Ждёт ли он следующего куска.
    pub const fn is_resting(&self) -> bool {
        self.resting.is_some()
    }

    /// Прощается с тем, кто ждёт следующего дела. Возвращается, когда он отпустил видеокарту.
    pub fn leaves(&mut self, nurse: &dyn Nurse) {
        if let Some(resting) = self.resting.take() {
            resting.talk.ends(nurse);
        }
    }

    /// Выполняет задание. Кусок того же отрезка отдают тому, кто рисовал прежний. Другой монтаж, размер или запись — другой процесс.
    pub fn make(
        &mut self,
        task: &CacheTask,
        minder: &dyn Minder,
        progress: &mut dyn FnMut(f32),
    ) -> Result<(), Stop> {
        let story = journal::helper(journal::Helper::CacheMaking);
        let made = self.run(task, minder, progress);
        story.is_over(match &made {
            Ok(()) | Err(Stop::Skipped(_)) => HelperIs::Done,
            Err(Stop::Cancelled) => HelperIs::Cancelled,
            Err(Stop::Failed(_) | Stop::NotStarted(_)) => HelperIs::Failed,
        });
        made
    }

    fn run(
        &mut self,
        task: &CacheTask,
        minder: &dyn Minder,
        progress: &mut dyn FnMut(f32),
    ) -> Result<(), Stop> {
        let line = to_line(task)?;
        let goes_on = |own: &Resting| {
            let next = task.frames();
            next.is_some_and(|next| next.shares_a_coder_with(&own.drawn))
        };
        if !self.resting.as_ref().is_some_and(goes_on) {
            self.leaves(minder.nurse());
        }
        let mut talk = match self.resting.take() {
            Some(resting) => resting.talk,
            None => self.starts(minder.nurse())?,
        };
        talk.asks(&line);
        match (talk.follow(minder, progress), task.frames()) {
            (Ended::Rests(made), Some(drawn)) => {
                let drawn = drawn.clone();
                self.resting = Some(Resting { talk, drawn });
                made
            }
            (Ended::Rests(made) | Ended::Leaves(made), _) => {
                // Следующая работа начнётся, только когда этот процесс отпустит видеокарту.
                talk.ends(minder.nurse());
                made
            }
        }
    }

    fn starts(&self, nurse: &dyn Nurse) -> Result<Talk, Stop> {
        let cannot_start = |error: std::io::Error| Stop::NotStarted(error.to_string());
        let mut command = Command::new(&self.program);
        share_cache_home(&mut command)
            .args(&self.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Жалобы драйвера остаются в терминале редактора.
            .stderr(Stdio::inherit());
        // Брошенного помощника убивает и дожидается тот, кто его завёл.
        let mut process = nurse.start(&mut command).map_err(cannot_start)?;
        let (Some(input), Some(output)) = (process.take_input(), process.take_output()) else {
            return Err("Cannot talk to the helper.".to_owned().into());
        };
        Ok(Talk {
            process,
            input: Some(input),
            messages: listen(output).map_err(cannot_start)?,
            is_held: false,
        })
    }
}

/// Разговор с живым помощником.
struct Talk {
    process: Box<dyn Running>,
    /// `None` — вход закрыли, и это значит «заканчивай».
    input: Option<ChildStdin>,
    messages: Receiver<HelperMessage>,
    /// Последняя просьба была подождать.
    is_held: bool,
}

/// Чем кончилось дело и что стало с помощником.
enum Ended {
    Leaves(Result<(), Stop>),
    /// Ждёт следующего.
    Rests(Result<(), Stop>),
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

impl Talk {
    fn asks(&mut self, line: &str) {
        let Some(input) = &mut self.input else {
            return;
        };
        let written = input.write_all(line.as_bytes());
        if let Err(error) = written.and_then(|()| input.flush()) {
            // Причину назовёт его молчание: он умер раньше, чем дочитал задание.
            eprintln!("cache: задание не передано: {error}");
        }
    }

    /// Ждёт, пока помощник выйдет сам. Зависшего останавливает тот, кто его завёл: сразу после этого помощника бросают.
    fn ends(mut self, nurse: &dyn Nurse) {
        self.input = None;
        let deadline = Instant::now() + CANCEL_PATIENCE;
        loop {
            match self.process.is_over() {
                Ok(false) if Instant::now() < deadline => {}
                Ok(_) => return,
                Err(error) => {
                    eprintln!("cache: не узнать, вышел ли помощник: {error}");
                    return;
                }
            }
            // Ждать велят или нет, а процесс ещё жив, и это тоже шаг.
            nurse.keeps_waiting();
            std::thread::sleep(CHECK_INTERVAL);
        }
    }

    /// Передаёт перемену: подождать или продолжать.
    fn holds(&mut self, is_held: bool) {
        if is_held == self.is_held {
            return;
        }
        let Some(input) = &mut self.input else {
            return;
        };
        self.is_held = is_held;
        let word = if is_held { Word::Hold } else { Word::Go };
        if writeln!(input, "{}", word.text()).is_err() {
            // Канал закрыт с той стороны: сейчас придёт итог или кончатся сообщения.
            eprintln!("cache: помощник не слышит просьбу {word:?}");
        }
    }

    fn follow(&mut self, minder: &dyn Minder, progress: &mut dyn FnMut(f32)) -> Ended {
        let mut deadline = Instant::now() + SILENCE_PATIENCE;
        loop {
            let wish = minder.wish();
            if wish == Wish::Leave && self.input.take().is_some() {
                deadline = Instant::now() + CANCEL_PATIENCE;
            }
            self.holds(wish == Wish::Hold);
            let is_asked_to_leave = self.input.is_none();
            let is_waiting = self.is_held && !is_asked_to_leave;
            if is_waiting {
                minder.rests();
            }
            let made = match self.messages.recv_timeout(CHECK_INTERVAL) {
                Ok(HelperMessage::Progress(done)) => {
                    progress(done as f32);
                    if !is_asked_to_leave {
                        deadline = Instant::now() + SILENCE_PATIENCE;
                    }
                    continue;
                }
                // Так говорит только экспорт.
                Ok(
                    HelperMessage::Draft(_)
                    | HelperMessage::Unimproved(_)
                    | HelperMessage::Shelved(_)
                    | HelperMessage::ReadyToPlace
                    | HelperMessage::Replaced,
                ) => continue,
                Ok(HelperMessage::Rests(why)) => {
                    let made = why.map_or(Ok(()), |why| Err(Stop::Skipped(why)));
                    return if is_asked_to_leave {
                        Ended::Leaves(made)
                    } else {
                        Ended::Rests(made)
                    };
                }
                Ok(HelperMessage::Finished) => Ok(()),
                Ok(HelperMessage::Skipped(why)) => Err(Stop::Skipped(why)),
                Ok(HelperMessage::Cancelled) => Err(Stop::Cancelled),
                Ok(HelperMessage::Failed(reason)) => Err(Stop::Failed(reason)),
                Err(RecvTimeoutError::Disconnected) if is_asked_to_leave => Err(Stop::Cancelled),
                Err(RecvTimeoutError::Disconnected) => {
                    Err("The helper stopped unexpectedly.".to_owned().into())
                }
                Err(RecvTimeoutError::Timeout) if is_waiting => {
                    // Молчит, потому что так попросили.
                    deadline = Instant::now() + SILENCE_PATIENCE;
                    continue;
                }
                Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => continue,
                Err(RecvTimeoutError::Timeout) if is_asked_to_leave => Err(Stop::Cancelled),
                Err(RecvTimeoutError::Timeout) => {
                    Err("The helper does not answer.".to_owned().into())
                }
            };
            return Ended::Leaves(made);
        }
    }
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
