//! Поток, который переносит заказанные видео из очереди ядра в общую и рассказывает ядру, как они идут.
//!
//! Двигает экспорт только он: окну и службе без окна остаётся смотреть. Поэтому свёрнутое окно, которому кадров никто не заказывает, видео не
//! останавливает.
use super::{
    EXPORT, Underway, VideoErrand, is_in_use,
    listed::Origins,
    refusals::{as_failure, failed, not_startable, not_written},
};
use crate::{
    export::{Attempt, ExportDesk, ExportPhase, ExportValidationError, Unimproved},
    helper_channel::HelperFailure,
    model::ids::ClipId,
};
use kernel::{Errand, Host, JobRun, Outcome, ProjectTurn, Report, Waker, WeakHost};
use media_engine::journal::{EXPORT_FAILED, EXPORT_FINISHED, EXPORT_STARTED};
use operations::wire::ids::Numbered as _;
use protocol::Revision;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Как часто смотреть на идущий экспорт. Не настройка: это задержка между словом помощника и рассказом о нём. Как часто клиентам
/// говорят о ходе, решает `progress_milliseconds` раздела `[clients]`, а такой задержки отмены человек не замечает. Каждый взгляд —
/// чтение одного канала под коротким замком.
const LOOKS_EVERY: Duration = Duration::from_millis(50);
/// Сколько ждать звонка ядра, когда экспортов нет. Новая работа будит раньше.
const ASLEEP: Duration = Duration::from_secs(3_600);

/// Под этим именем в итоге работы лежат клипы, которым не досталось улучшения. Нет таких — нет и имени.
const UNIMPROVED: &str = "unimproved";

/// А под этим — клипы, где маски и привязки держатся на прежнем видео: файл подменили.
const FORMER_VIDEO: &str = "former_video";

/// Имени клипа чужой программе не называют, а по номеру она его найдёт.
fn told_of(clips: &[Unimproved]) -> Value {
    let told = clips.iter().filter(|own| !own.lacks.is_empty());
    let told = told.map(|own| {
        json!({
            "clip": ClipId::from_value(own.clip).name(),
            "lacks": own.lacks,
        })
    });
    told.collect()
}

/// Где владелец узнаёт подробности провала: заказчику их не говорят.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerReads {
    /// В списке своего окна.
    TheList,
    /// В терминале: окна у службы нет.
    TheTerminal,
}

/// Живёт, пока экспорты кому-то нести в общую очередь.
pub struct ExportWorker {
    is_over: Arc<AtomicBool>,
    waker: Waker,
    thread: Option<JoinHandle<()>>,
}

impl ExportWorker {
    /// `patience` — сколько помощнику можно молчать: зависший сам не кончится никогда, а за ним стоят все остальные.
    pub(super) fn start(
        host: &Host,
        (desk, origins): (ExportDesk, Origins),
        owner: OwnerReads,
        patience: Duration,
    ) -> std::io::Result<Self> {
        let mut ear = host.ear_for_executors(&[EXPORT]);
        let waker = ear.waker();
        let is_over = Arc::<AtomicBool>::default();
        if owner == OwnerReads::TheTerminal {
            desk.queue().is_never_watched();
        }
        let mut carrier = Carrier {
            host: host.weak(),
            desk,
            origins,
            owner,
            patience,
            carried: None,
        };
        let should_leave = Arc::clone(&is_over);
        let thread = std::thread::Builder::new()
            .name("exports".into())
            .spawn(move || {
                while !should_leave.load(Ordering::Acquire) {
                    let Some(until_next) = carrier.step() else {
                        return;
                    };
                    ear.wait_for_news(until_next);
                }
                carrier.drop_everything();
            })?;
        Ok(Self {
            is_over,
            waker,
            thread: Some(thread),
        })
    }
}

impl Drop for ExportWorker {
    /// Начатое отменяется: помощник не переживает редактор.
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Release);
        self.waker.wake();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("Поток экспорта упал");
        }
    }
}

/// Экспорт, который сейчас и в ядре, и в общей очереди.
struct Carried {
    run: JobRun,
    /// Именно та попытка, которую заказали: строку могут повторить снова.
    attempt: Attempt,
    revision: Revision,
    /// Сколько кадров будет в файле: для записей в общий журнал.
    frames: u64,
    /// Файл, который видео займёт.
    output: PathBuf,
    heard: Heard,
    /// Для какой версии открытого проекта сверено, что он не стоит на файле, который заменят.
    guarded: Option<(ProjectTurn, Revision)>,
    _underway: Underway,
}

/// Когда помощник в последний раз подал голос.
struct Heard {
    words: u64,
    at: Instant,
}

struct Carrier {
    host: WeakHost,
    desk: ExportDesk,
    origins: Origins,
    owner: OwnerReads,
    patience: Duration,
    carried: Option<Carried>,
}

impl Carrier {
    /// Один шаг. Отвечает, сколько можно спать; `None` — сессии больше нет.
    fn step(&mut self) -> Option<Duration> {
        let host = self.host.upgrade()?;
        let Some(mut carried) = self.carried.take() else {
            let Some(run) = host.start_next_job(&[EXPORT]) else {
                return Some(ASLEEP);
            };
            self.begin(&host, run);
            return Some(Duration::ZERO);
        };
        self.guard_sources(&host, &mut carried);
        let awaits_word = {
            let mut queue = self.desk.queue();
            if carried.run.should_stop() {
                queue.cancel_attempt(&carried.attempt);
            }
            // Помощник кеша, у которого кодер, об экспорте уже слышал и выходит. Не выйдет — кончится терпение и здесь.
            if !self.desk.is_coder_lent() {
                queue.advance();
            }
            if queue.heard() != carried.heard.words {
                carried.heard = Heard {
                    words: queue.heard(),
                    at: Instant::now(),
                };
            } else if carried.heard.at.elapsed() >= self.patience {
                queue.give_up(&carried.attempt);
            }
            queue.awaits_word(&carried.attempt)
        };
        if awaits_word {
            self.answer_the_helper(&host, &carried);
        }
        let outcome = match carried.attempt.phase() {
            ExportPhase::Queued | ExportPhase::Cancelling => None,
            ExportPhase::Running { progress } => {
                let report = Report {
                    progress: Some(progress),
                    memory_bytes: 0,
                };
                host.report_job(&carried.run, report);
                None
            }
            ExportPhase::Succeeded => {
                let mut output = json!({ "revision": carried.revision });
                let left = carried.attempt.unimproved();
                if left.iter().any(|own| !own.lacks.is_empty()) {
                    output[UNIMPROVED] = told_of(&left);
                }
                let former = left.iter().filter(|own| own.is_from_former_video);
                let former: Vec<_> = former
                    .map(|own| ClipId::from_value(own.clip).name())
                    .collect();
                if !former.is_empty() {
                    output[FORMER_VIDEO] = json!(former);
                }
                trace::event(&EXPORT_FINISHED)
                    .about(journal_job(&carried.run))
                    .value(trace::Value::count(carried.frames))
                    .send();
                Some(Outcome::Done(Some(output)))
            }
            ExportPhase::Failed(reason) => {
                self.tell_the_owner(&reason, journal_job(&carried.run));
                Some(Outcome::Failed(not_written(&reason)))
            }
            ExportPhase::Cancelled => Some(Outcome::Stopped),
        };
        let Some(outcome) = outcome else {
            self.carried = Some(carried);
            return Some(LOOKS_EVERY);
        };
        end(&host, carried.run, outcome);
        self.desk.tell_if_empty();
        Some(Duration::ZERO)
    }

    /// Помощник дописал и ждёт слова. Право сверяют в этот самый миг: отозванное раньше в файл не ляжет.
    fn answer_the_helper(&self, host: &Host, carried: &Carried) {
        // Ядро спрашивают без замка очереди.
        let is_wanted = host.is_still_wanted(&carried.run);
        let mut queue = self.desk.queue();
        if is_wanted {
            queue.give_word(&carried.attempt);
        } else {
            queue.cancel_attempt(&carried.attempt);
        }
    }

    /// Пока видео пишется, могли открыть проект, который стоит на заменяемом файле, или добавить этот файл в монтаж. Тогда видео останавливают: своё место оно займёт в самом конце.
    fn guard_sources(&self, host: &Host, carried: &mut Carried) {
        let now = (host.project_turn(), host.revision());
        if carried.guarded.replace(now) == Some(now) {
            return;
        }
        if is_in_use(host, &carried.output) {
            let error = ExportValidationError::WouldReplaceSource;
            let why = as_failure(error, &carried.output);
            self.desk.queue().abandon(&carried.attempt, why);
        }
    }

    /// Подробности провала — владельцу, а не заказчику: в них бывают пути и имена чужих файлов. В чёрный ящик провал заносят отсюда: журнал
    /// помощника туда не попадает, а кадра, который сделал бы это за нас, у свёрнутого окна нет.
    fn tell_the_owner(&self, reason: &HelperFailure, job: trace::JobId) {
        if self.owner == OwnerReads::TheTerminal {
            eprintln!("Видео не записалось: {reason:?}");
        }
        trace::event(&EXPORT_FAILED).about(job).send();
    }

    fn begin(&mut self, host: &Host, mut run: JobRun) {
        let errand = run.take_errand().and_then(Errand::open::<VideoErrand>);
        let Some(errand) = errand else {
            // Такую работу завёл не [`super::ExportActions`]: писать нечего.
            return end(host, run, Outcome::Failed(failed()));
        };
        let VideoErrand {
            enlisted,
            revision,
            underway,
            ..
        } = &*errand;
        self.origins.is_begun(enlisted.id(), run.id());
        if run.should_stop() {
            // Право отозвали или работу отменили, пока её доставали из очереди.
            return end(host, run, Outcome::Stopped);
        }
        if !enlisted.attempt().settle(&|| run.should_stop()) {
            return end(host, run, Outcome::Stopped);
        }
        // Пока работа ждала, папка могла исчезнуть. На диск ходят без замка очереди.
        let output = &enlisted.snapshot().request().output;
        let checked = enlisted.snapshot().check_destination();
        let checked = checked.and_then(|()| {
            // За это время могли открыть и другой проект.
            let is_free = !is_in_use(host, output);
            is_free
                .then_some(())
                .ok_or(ExportValidationError::WouldReplaceSource)
        });
        if let Err(error) = checked {
            let mut queue = self.desk.queue();
            queue.fail(enlisted.attempt(), as_failure(error, output));
            drop(queue);
            return end(host, run, Outcome::Failed(not_startable(error)));
        }
        let mut queue = self.desk.queue();
        if !queue.call(enlisted.attempt()) {
            // Строку отменил человек, а до работы это ещё не дошло.
            drop(queue);
            return end(host, run, Outcome::Stopped);
        }
        // Помощник пишет свой журнал, и в общий он не попадает. Без этой записи и записи о готовом файле путь от правки до файла
        // обрывался бы: работа в ядре связана с просьбой, а не с версией монтажа, которую она выводит.
        let frames = enlisted.snapshot().request().frames_in_file();
        trace::event(&EXPORT_STARTED)
            .about(journal_job(&run))
            .caused_by(trace::RevisionId::new(revision.0))
            .value(trace::Value::count(frames))
            .send();
        queue.guard(enlisted.attempt(), self.patience);
        self.carried = Some(Carried {
            frames,
            run,
            attempt: enlisted.attempt().clone(),
            revision: *revision,
            output: enlisted.snapshot().request().output.clone(),
            guarded: None,
            heard: Heard {
                words: queue.heard(),
                at: Instant::now(),
            },
            _underway: underway.clone(),
        });
    }

    fn drop_everything(&mut self) {
        if let Some(carried) = self.carried.take() {
            self.desk.queue().cancel_attempt(&carried.attempt);
        }
    }
}

/// Номер работы, каким его знает журнал: тот же, что у записей ядра о ней.
fn journal_job(run: &JobRun) -> trace::JobId {
    trace::JobId::new(run.id().0)
}

/// Файл уже лежит на месте или его не будет: опоздать этому итогу некуда, и входы у него те же.
fn end(host: &Host, run: JobRun, outcome: Outcome) {
    let same = run.versions().clone();
    let _ = host.finish_job(run, outcome, &same);
}
