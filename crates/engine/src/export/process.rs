//! Сторона редактора: запускает помощника, пересказывает его сообщения и убирает за ним.
use super::protocol::{ExportTask, HELPER_FLAG, PLACE_WORD};
use super::queue::{ExportRun, ExportRunner, ExportSnapshot, RunEvent};
use crate::{
    cache_folder::share_cache_home,
    helper_channel::{HelperMessage, to_line},
    journal::{self, Helper, HelperIs},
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
        mpsc::{Receiver, Sender, TryRecvError, channel},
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
    fn start(
        &mut self,
        snapshot: &ExportSnapshot,
        word_wait: Duration,
    ) -> Result<Box<dyn ExportRun>, String> {
        let task = to_line(&ExportTask::new(snapshot, word_wait)?)?;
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
            talk: Mutex::new(Talk {
                input: Some(input),
                is_cancelled: false,
            }),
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
            is_over: false,
            orphaned: None,
        }))
    }
}

/// Общее для окна и следящего потока.
struct Link {
    child: Mutex<Child>,
    talk: Mutex<Talk>,
}

/// Канал и просьба остановиться лежат под одним замком: иначе отмена, пришедшая в самом конце передачи задания, застала бы канал
/// ещё занятым, а тот, кто передаёт, её уже не увидел бы.
struct Talk {
    /// Закрытый канал — просьба остановиться. `None` — закрыт или в руках того, кто передаёт задание.
    input: Option<ChildStdin>,
    is_cancelled: bool,
}

impl Link {
    /// Не ждёт: если поток ещё передаёт задание, канал закроет он сам, как только закончит.
    fn cancel(&self) {
        let mut talk = lock(&self.talk);
        talk.is_cancelled = true;
        talk.input = None;
    }

    /// Канал на время передачи задания. Пишут в него без замка: помощник может читать медленно, а отмена ждать не должна.
    fn take_input(&self) -> Option<ChildStdin> {
        lock(&self.talk).input.take()
    }

    /// Задание передано. Попросили за это время остановиться — канал закрывается здесь же.
    fn return_input(&self, input: ChildStdin) {
        let mut talk = lock(&self.talk);
        if !talk.is_cancelled {
            talk.input = Some(input);
        }
    }

    /// Говорит помощнику поставить файл. Канал уже закрыт — дело отменили, и говорить незачем.
    fn place(&self) {
        let mut talk = lock(&self.talk);
        let Some(input) = talk.input.as_mut() else {
            return;
        };
        let said = writeln!(input, "{PLACE_WORD}").and_then(|()| input.flush());
        if let Err(error) = said {
            // Помощника уже нет: чем он кончил, расскажет его выход.
            eprintln!("export: слово о переезде не передано: {error}");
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
        lock(&self.talk).is_cancelled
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
    /// Последнее слово о работе уже отдано: закрытый канал после него — обычный конец следящего потока.
    is_over: bool,
    /// Итог, который скажем сами, когда помощник выйдет: следящий поток умер, не сказав своего.
    orphaned: Option<RunEvent>,
}

impl HelperRun {
    /// Канал событий закрыт. Если итога так и не было, ждать его больше не от кого: помощника просят уйти (закрытый канал к нему), не ушедшего добивают, и только тогда называют итог —
    /// следующему экспорту нужна та же видеокарта.
    fn end_without_a_watcher(&mut self) -> Option<RunEvent> {
        if self.is_over {
            return None;
        }
        // Решается один раз и до нашей собственной отмены: просил ли остановиться тот, кто заказывал.
        let is_cancelled = self.link.is_cancelled();
        let verdict = self.orphaned.get_or_insert_with(|| {
            if is_cancelled {
                return RunEvent::Cancelled;
            }
            let reason =
                "The editor lost contact with the exporter. Check whether the file was written.";
            RunEvent::Failed(reason.to_owned().into())
        });
        let verdict = verdict.clone();
        self.cancel_within(self.cancel_patience);
        // Ошибка ожидания значит, что следить уже не за кем.
        let is_running = matches!(lock(&self.link.child).try_wait(), Ok(None));
        if is_running {
            return None;
        }
        self.is_over = true;
        Some(verdict)
    }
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
        match self.events.try_recv() {
            Ok(event) => {
                self.is_over |= event.is_last();
                Some(event)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => self.end_without_a_watcher(),
        }
    }

    fn cancel(&mut self) {
        self.cancel_within(self.cancel_patience);
    }

    fn cancel_within(&mut self, patience: Duration) {
        self.link.cancel();
        let at = Instant::now() + patience;
        self.kill_at = Some(self.kill_at.map_or(at, |planned| planned.min(at)));
    }

    fn place(&mut self) {
        self.link.place();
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
        let story = journal::helper(Helper::Export);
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
                Ok(HelperMessage::Unimproved(clips)) => self.report(RunEvent::Unimproved(clips)),
                Ok(HelperMessage::ReadyToPlace) => self.report(RunEvent::ReadyToPlace),
                Ok(HelperMessage::Replaced) => self.report(RunEvent::Replaced),
                Ok(HelperMessage::Shelved(own)) => self.report(RunEvent::Shelved(own)),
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
            Some(
                HelperMessage::Progress(_)
                | HelperMessage::Draft(_)
                | HelperMessage::Unimproved(_)
                | HelperMessage::Shelved(_)
                | HelperMessage::ReadyToPlace
                | HelperMessage::Replaced
                | HelperMessage::Skipped(_)
                | HelperMessage::Rests(_),
            )
            | None => self.after_a_crash(draft.as_ref(), &status),
        };
        story.is_over(match &event {
            RunEvent::Cancelled => HelperIs::Cancelled,
            RunEvent::Failed(_) => HelperIs::Failed,
            _ => HelperIs::Done,
        });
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
        // Отменили раньше, чем начали: помощник увидит закрытый канал и выйдет сам.
        let Some(mut input) = self.link.take_input() else {
            return;
        };
        if let Err(error) = input
            .write_all(task.as_bytes())
            .and_then(|()| input.flush())
        {
            // Причину назовёт код выхода помощника: он умер раньше, чем дочитал задание.
            eprintln!("export: задание не передано: {error}");
        }
        self.link.return_input(input);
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
