//! Сторона редактора: запускает помощника, пересказывает его сообщения и убирает за ним.
use super::protocol::{ExportTask, HELPER_FLAG};
use super::queue::{ExportRun, ExportRunner, ExportSnapshot, RunEvent};
use crate::{
    cache_folder::share_cache_home,
    helper_channel::{HelperMessage, to_line},
};
use media_engine::{
    export::{DraftFile, DraftOfAnother},
    playback::Wake,
};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

/// Своя же программа. Ссылка ядра верна, даже если файл программы заменили после запуска.
const THIS_PROGRAM: &str = "/proc/self/exe";
/// Сколько ждать, что помощник остановится сам. Зависшую видеокарту он не дождётся никогда.
const CANCEL_PATIENCE: Duration = Duration::from_secs(8);
/// За это время после отмены помощника уже точно нет: терпение, а за ним — выход убитого.
pub const HELPER_LEAVES_WITHIN: Duration = Duration::from_secs(10);
const EXIT_CHECK_INTERVAL: Duration = Duration::from_millis(20);

/// Запускает помощника на каждый экспорт: свежий процесс не наследует ничего от прошлого.
pub struct HelperProcess {
    program: OsString,
    arguments: Vec<OsString>,
    /// Будит окно, когда от помощника пришло сообщение.
    wake: Wake,
    cancel_patience: Duration,
}

impl HelperProcess {
    pub fn new(wake: Wake) -> Self {
        Self {
            program: THIS_PROGRAM.into(),
            arguments: vec![HELPER_FLAG.into()],
            wake,
            cancel_patience: CANCEL_PATIENCE,
        }
    }
}

impl ExportRunner for HelperProcess {
    fn start(&mut self, snapshot: &ExportSnapshot) -> Result<Box<dyn ExportRun>, String> {
        let task = to_line(&ExportTask::new(snapshot)?)?;
        let cannot_start = |error: std::io::Error| format!("Cannot start the exporter: {error}");
        let mut child = share_cache_home(&mut Command::new(&self.program))
            .args(&self.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Жалобы драйвера остаются в терминале редактора.
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(cannot_start)?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("Cannot talk to the exporter.".to_owned());
        };
        let link = Arc::new(Link {
            child: Mutex::new(child),
            input: Mutex::new(Some(input)),
            cancelled: AtomicBool::new(false),
        });
        let (sender, events) = channel();
        let watch = Watch {
            link: link.clone(),
            events: sender,
            wake: self.wake.clone(),
            output: snapshot.request().output.clone(),
        };
        let spawned = std::thread::Builder::new()
            .name("export-watch".into())
            .spawn(move || watch.run(&task, output));
        if let Err(error) = spawned {
            // Без задания помощник увидит закрытый канал и выйдет сам.
            link.cancel();
            return Err(cannot_start(error));
        }
        Ok(Box::new(HelperRun {
            link,
            events,
            cancel_patience: self.cancel_patience,
            kill_at: None,
        }))
    }
}

/// Общее для окна и следящего потока.
struct Link {
    child: Mutex<Child>,
    /// Закрытый канал — просьба остановиться.
    input: Mutex<Option<ChildStdin>>,
    cancelled: AtomicBool,
}

impl Link {
    /// Не ждёт: если поток ещё передаёт задание, канал закроет он сам.
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Ok(mut input) = self.input.try_lock() {
            *input = None;
        }
    }

    /// Ждёт выхода, отпуская замок между проверками: зависшего помощника ещё могут добить.
    fn wait(&self) -> std::io::Result<ExitStatus> {
        loop {
            if let Some(status) = lock(&self.child).try_wait()? {
                return Ok(status);
            }
            std::thread::sleep(EXIT_CHECK_INTERVAL);
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Под этими замками нет данных, которые испортила бы паника другого потока.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct HelperRun {
    link: Arc<Link>,
    events: Receiver<RunEvent>,
    cancel_patience: Duration,
    kill_at: Option<Instant>,
}

impl ExportRun for HelperRun {
    fn poll(&mut self) -> Option<RunEvent> {
        if self.kill_at.is_some_and(|at| Instant::now() >= at) {
            self.kill_at = None;
            // Процессу, который уже вышел, это не повредит.
            if let Err(error) = lock(&self.link.child).kill() {
                eprintln!("export: помощник не остановлен: {error}");
            }
        }
        self.events.try_recv().ok()
    }

    fn cancel(&mut self) {
        self.link.cancel();
        self.kill_at = Some(Instant::now() + self.cancel_patience);
    }
}

impl Drop for HelperRun {
    fn drop(&mut self) {
        self.link.cancel();
    }
}

/// Поток, который ведёт одного помощника от задания до выхода.
struct Watch {
    link: Arc<Link>,
    events: Sender<RunEvent>,
    wake: Wake,
    /// Куда ложится готовый файл.
    output: PathBuf,
}

impl Watch {
    fn run(self, task: &str, output: ChildStdout) {
        self.hand_over(task);
        let mut last = None;
        let mut draft = None;
        for line in BufReader::new(output).lines() {
            let line = match line {
                Ok(line) => line,
                Err(error) => {
                    eprintln!("export: связь с помощником потеряна: {error}");
                    break;
                }
            };
            match serde_json::from_str(&line) {
                Ok(HelperMessage::Progress(done)) => self.report(RunEvent::Progress(done as f32)),
                Ok(HelperMessage::Draft(told)) => draft = self.find(told),
                Ok(message) => {
                    last = Some(message);
                    break;
                }
                // Системные библиотеки иногда печатают в stdout своё.
                Err(_) => eprintln!("export: {line}"),
            }
        }
        // Следующий экспорт начнётся, только когда этот процесс отпустит видеокарту.
        let status = self.link.wait();
        let event = match last {
            Some(HelperMessage::Finished) => RunEvent::Finished,
            Some(HelperMessage::Failed(reason)) => RunEvent::Failed(reason),
            Some(HelperMessage::Cancelled) => RunEvent::Cancelled,
            // Итога не сказано: помощник упал, или его добили.
            Some(HelperMessage::Progress(_) | HelperMessage::Draft(_)) | None => {
                self.after_a_crash(draft.as_ref(), &status)
            }
        };
        self.report(event);
    }

    fn after_a_crash(
        &self,
        draft: Option<&DraftOfAnother>,
        status: &std::io::Result<ExitStatus>,
    ) -> RunEvent {
        if let Some(draft) = draft {
            // Успел поставить готовый файл на место — значит, успел. Ни отмена, ни падение после этого его не отменяют.
            if draft.is_published() {
                return RunEvent::Finished;
            }
            if let Err(error) = draft.remove() {
                let output = self.output.display();
                eprintln!("export: временный файл {output} не удалён: {error}");
            }
        }
        if self.link.is_cancelled() {
            return RunEvent::Cancelled;
        }
        let status = match status {
            Ok(status) => status.to_string(),
            Err(error) => error.to_string(),
        };
        RunEvent::Failed(format!("The exporter stopped unexpectedly ({status}).").into())
    }

    fn hand_over(&self, task: &str) {
        let mut input = lock(&self.link.input);
        if let Some(pipe) = input.as_mut()
            && let Err(error) = pipe.write_all(task.as_bytes()).and_then(|()| pipe.flush())
        {
            // Причину назовёт код выхода помощника: он умер раньше, чем дочитал задание.
            eprintln!("export: задание не передано: {error}");
        }
        if self.link.is_cancelled() {
            *input = None;
        }
    }

    /// Находит временный файл сразу, пока папку не переименовали: убирать, если придётся, будут в ней же.
    fn find(&self, draft: DraftFile) -> Option<DraftOfAnother> {
        let output = self.output.display();
        match DraftOfAnother::find(&self.output, draft) {
            Ok(Some(found)) => Some(found),
            Ok(None) => {
                eprintln!("export: рядом с {output} временного файла нет: папку подменили?");
                None
            }
            Err(error) => {
                eprintln!("export: папка файла {output} не открылась: {error}");
                None
            }
        }
    }

    fn report(&self, event: RunEvent) {
        // Получателя нет, если редактор уже бросил этот экспорт: рассказывать некому.
        if self.events.send(event).is_ok() {
            (self.wake)();
        }
    }
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
