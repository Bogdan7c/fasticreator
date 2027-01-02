//! Поток, который переносит заказанные видео из очереди ядра в общую и рассказывает ядру, как они идут.
//!
//! Двигает экспорт только он: окну и службе без окна остаётся смотреть. Поэтому свёрнутое окно, которому кадров никто не заказывает, видео не
//! останавливает.
use super::{
    EXPORT, VideoErrand,
    listed::Origins,
    refusals::{as_failure, failed, not_startable, not_written, silent},
    source_paths,
    survey::{Follow, PlaceCheck, Survey, Verdict},
};
use crate::{
    export::{Attempt, ExportDesk, ExportPhase, ExportValidationError, Unimproved},
    helper_channel::HelperFailure,
    model::ids::ClipId,
    refusal::EngineRefusal,
};
use kernel::{Errand, Host, JobRun, Outcome, ProjectTurn, Report, Waker, WeakHost};
use media_engine::journal::{EXPORT_FAILED, EXPORT_FINISHED, EXPORT_STARTED};
use operations::wire::ids::Numbered as _;
use protocol::Revision;
use serde_json::{Value, json};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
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
/// Как часто смотреть, не пришла ли сверка диска. Не настройка: это задержка перед началом и перед последним переездом файла.
const LOOKS_AT_DISK_EVERY: Duration = Duration::from_millis(10);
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
        follow: Follow,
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
            follow,
            carried: None,
        };
        let should_leave = Arc::clone(&is_over);
        let thread = std::thread::Builder::new()
            .name("exports".into())
            .spawn(move || {
                while !should_leave.load(Ordering::Acquire) {
                    // Упавший шаг не уносит с собой поток: иначе видео навсегда остались бы «пишутся», а следующие — ждали бы.
                    // Слова паники уже в потоке ошибок.
                    let until_next = match catch_unwind(AssertUnwindSafe(|| carrier.step())) {
                        Ok(Some(until_next)) => until_next,
                        Ok(None) => return,
                        // Разбор упавшего тоже может упасть: тогда следующий заход заканчивает то, что осталось.
                        Err(_) => catch_unwind(AssertUnwindSafe(|| carrier.recover()))
                            .unwrap_or(LOOKS_EVERY),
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

/// Экспорт, который сейчас и в ядре, и в общей очереди. Лежит в [`Carrier`] всё время, пока им заняты, а не на стеке шага:
/// упадёт шаг — будет что закончить.
struct Carried {
    run: JobRun,
    /// Поручение ядра. Держат до конца: отпущенное раньше, оно само сочло бы заказ отменённым.
    errand: Arc<VideoErrand>,
    /// Именно та попытка, которую заказали: строку могут повторить снова.
    attempt: Attempt,
    /// Сколько кадров будет в файле: для записей в общий журнал.
    frames: u64,
    /// Файл, который видео займёт.
    output: PathBuf,
    heard: Heard,
    /// Для какой версии открытого проекта сверено, что он не стоит на файле, который заменят.
    guarded: Option<(ProjectTurn, Revision)>,
    /// Идущая сверка диска. Не больше одной за раз.
    look: Option<Look>,
    /// Всё проверено, и помощника можно было звать.
    is_admitted: bool,
    /// Шаг на этом видео уже падал.
    has_crashed: bool,
}

struct Look {
    purpose: Purpose,
    survey: Survey,
}

/// Ради чего читают диск.
enum Purpose {
    /// Можно ли вообще начинать.
    Admission,
    /// Проект поправили, пока видео пишется.
    Guard,
    /// Помощник ждёт слова. `read` — исходники открытых веток, какими их прочли.
    Word { read: Vec<String> },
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
    /// Куда ведёт путь на диске.
    follow: Follow,
    carried: Option<Carried>,
}

impl Carrier {
    /// Один шаг. Отвечает, сколько можно спать; `None` — сессии больше нет.
    fn step(&mut self) -> Option<Duration> {
        let host = self.host.upgrade()?;
        if self.carried.is_none() {
            let Some(run) = host.start_next_job(&[EXPORT]) else {
                return Some(ASLEEP);
            };
            self.begin(&host, run);
            return Some(Duration::ZERO);
        }
        // Отмена и отзыв права — раньше всего, что связано с диском.
        if let Some(carried) = &self.carried
            && carried.run.should_stop()
        {
            self.desk.queue().cancel_attempt(&carried.attempt);
        }
        if let Some(outcome) = self.look_at_disk(&host) {
            self.finish(&host, outcome);
            self.desk.tell_if_empty();
            return Some(Duration::ZERO);
        }
        self.guard_sources(&host);
        let carried = self.carried.as_mut()?;
        // Помощник кеша, у которого кодер, об экспорте уже слышал и выходит. Не выйдет — кончится терпение и здесь.
        if !self.desk.is_coder_lent() {
            self.desk.advance();
        }
        let is_checking_word = matches!(
            carried.look,
            Some(Look {
                purpose: Purpose::Word { .. },
                ..
            })
        );
        let awaits_word = {
            let mut queue = self.desk.queue();
            if queue.heard() != carried.heard.words {
                carried.heard = Heard {
                    words: queue.heard(),
                    at: Instant::now(),
                };
            } else if carried.is_admitted
                && !is_checking_word
                && carried.heard.at.elapsed() >= self.patience
            {
                queue.give_up(&carried.attempt);
            }
            queue.awaits_word(&carried.attempt)
        };
        if awaits_word && !is_checking_word {
            let read = source_paths(&host);
            self.start_look(&host, Purpose::Word { read }, None);
        }
        let carried = self.carried.as_mut()?;
        let waits_for_disk = carried.look.is_some();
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
                let mut output = json!({ "revision": carried.errand.revision });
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
                let job = journal_job(&carried.run);
                self.tell_the_owner(&reason, job);
                Some(Outcome::Failed(not_written(&reason)))
            }
            ExportPhase::Cancelled => Some(Outcome::Stopped),
        };
        let Some(outcome) = outcome else {
            return Some(if waits_for_disk {
                LOOKS_AT_DISK_EVERY
            } else {
                LOOKS_EVERY
            });
        };
        self.finish(&host, outcome);
        self.desk.tell_if_empty();
        Some(Duration::ZERO)
    }

    /// Кончает работу того, что вели.
    fn finish(&mut self, host: &Host, outcome: Outcome) {
        if let Some(carried) = self.carried.take() {
            end(host, carried.run, outcome);
        }
    }

    /// Шаг упал. Видео, на котором это случилось, кончается названной причиной: помощника останавливают обычной дорогой, а
    /// следующие шаги доводят работу до конца и берутся за следующее видео. Упало на нём же снова — его бросают, не дожидаясь
    /// помощника. Отвечает, сколько можно спать.
    fn recover(&mut self) -> Duration {
        // Вести было нечего, а ждущие в ядре видео могут быть: на них посмотрят немного погодя, а не сразу по кругу.
        let Some(carried) = &mut self.carried else {
            return LOOKS_EVERY;
        };
        let why = HelperFailure::Engine(EngineRefusal::ExportCrashed);
        if !std::mem::replace(&mut carried.has_crashed, true) {
            self.desk
                .queue()
                .abandon_after_a_crash(&carried.attempt, why);
            return LOOKS_EVERY;
        }
        self.desk.queue().forsake(&carried.attempt, why.clone());
        let job = journal_job(&carried.run);
        self.tell_the_owner(&why, job);
        let refusal = not_written(&why);
        if let Some(host) = self.host.upgrade() {
            self.finish(&host, Outcome::Failed(refusal));
        }
        self.desk.tell_if_empty();
        Duration::ZERO
    }

    /// Забирает готовую сверку диска и делает по ней то, ради чего её начинали. `Some` — работа кончена.
    fn look_at_disk(&mut self, host: &Host) -> Option<Outcome> {
        let carried = self.carried.as_mut()?;
        let look = carried.look.as_mut()?;
        // Половина терпения помощника: столько он ждёт слова, и что читать нечего, должно выясниться раньше.
        let verdict = look.survey.poll(self.patience / 2)?;
        let purpose = carried.look.take()?.purpose;
        match purpose {
            Purpose::Admission => return self.admit(verdict),
            // Посреди записи смотрят только на то, не стал ли файл исходником. Что не прочиталось, решит сверка перед словом.
            Purpose::Guard => {
                let error = ExportValidationError::WouldReplaceSource;
                if verdict == Verdict::Refused(error) {
                    let why = as_failure(error, &carried.output);
                    self.desk.queue().abandon(&carried.attempt, why);
                }
            }
            Purpose::Word { read } => {
                Self::answer_the_helper(&self.desk, host, carried, &read, verdict)
            }
        }
        None
    }

    /// Помощник дописал и ждёт слова. Всё, от чего слово зависит, только что сверено: не стал ли заменяемый файл исходником
    /// (ссылку исходника могли перевести, и проект от этого не меняется). Остаются право и отмена.
    fn answer_the_helper(
        desk: &ExportDesk,
        host: &Host,
        carried: &mut Carried,
        read: &[String],
        verdict: Verdict,
    ) {
        let why = match verdict {
            Verdict::Free => None,
            Verdict::Refused(error) => Some(as_failure(error, &carried.output)),
            Verdict::Unknown(path) => Some(silent(&path)),
        };
        if let Some(why) = why {
            desk.queue().abandon(&carried.attempt, why);
            return;
        }
        // Пока читали диск, в монтаж могли добавить этот самый файл: прочтённое устарело, на этом же шаге начнут заново.
        if source_paths(host) != read {
            return;
        }
        // Право и отмену — последними: чтение диска тянется сколько угодно. Ядро спрашивают без замка очереди.
        let is_wanted = host.is_still_wanted(&carried.run);
        let mut queue = desk.queue();
        if is_wanted {
            queue.give_word(&carried.attempt);
        } else {
            queue.cancel_attempt(&carried.attempt);
        }
        // Всё это время молчал не помощник: он ждал нас.
        carried.heard.at = Instant::now();
    }

    /// Пока видео пишется, могли открыть проект, который стоит на заменяемом файле, или добавить этот файл в монтаж. Тогда видео останавливают: своё место оно займёт в самом конце.
    fn guard_sources(&mut self, host: &Host) {
        let Some(carried) = &mut self.carried else {
            return;
        };
        // Идущую сверку не бросают ради новой: молчащий диск копил бы по потоку на каждую правку.
        if !carried.is_admitted || carried.look.is_some() {
            return;
        }
        let now = (host.project_turn(), host.revision());
        if carried.guarded.replace(now) != Some(now) {
            self.start_look(host, Purpose::Guard, None);
        }
    }

    /// Начинает сверять место видео с исходниками всех открытых веток и самого заказанного монтажа.
    fn start_look(&mut self, host: &Host, purpose: Purpose, place: Option<PlaceCheck>) {
        let Some(carried) = &mut self.carried else {
            return;
        };
        let mut sources = carried.errand.enlisted.snapshot().source_paths();
        sources.extend(source_paths(host));
        sources.sort();
        sources.dedup();
        let sources = sources.into_iter().map(PathBuf::from).collect();
        let follow = Arc::clone(&self.follow);
        let survey = Survey::start(follow, place, carried.output.clone(), sources);
        carried.look = Some(Look { purpose, survey });
    }

    /// Сверка перед помощником пришла. `Some` — писать не будут, и это итог работы.
    fn admit(&mut self, verdict: Verdict) -> Option<Outcome> {
        let carried = self.carried.as_mut()?;
        let refused = match verdict {
            Verdict::Free => None,
            Verdict::Refused(error) => {
                Some((as_failure(error, &carried.output), not_startable(error)))
            }
            Verdict::Unknown(path) => {
                let why = silent(&path);
                let refusal = not_written(&why);
                Some((why, refusal))
            }
        };
        if let Some((why, refusal)) = refused {
            self.desk.queue().fail(&carried.attempt, why);
            return Some(Outcome::Failed(refusal));
        }
        // За это время право могли отозвать.
        if carried.run.should_stop() {
            return Some(Outcome::Stopped);
        }
        let mut queue = self.desk.queue();
        if !queue.call(&carried.attempt) {
            // Строку отменил человек, а до работы это ещё не дошло.
            return Some(Outcome::Stopped);
        }
        // Помощник пишет свой журнал, и в общий он не попадает. Без этой записи и записи о готовом файле путь от правки до файла
        // обрывался бы: работа в ядре связана с просьбой, а не с версией монтажа, которую она выводит.
        trace::event(&EXPORT_STARTED)
            .about(journal_job(&carried.run))
            .caused_by(trace::RevisionId::new(carried.errand.revision.0))
            .value(trace::Value::count(carried.frames))
            .send();
        queue.guard(&carried.attempt, self.patience);
        carried.is_admitted = true;
        carried.heard.at = Instant::now();
        None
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
        let request = errand.enlisted.snapshot().request();
        // Записывают раньше всего остального: упадёт что-то дальше — будет кому закончить и строку, и работу.
        self.carried = Some(Carried {
            attempt: errand.enlisted.attempt().clone(),
            frames: request.frames_in_file(),
            output: request.output.clone(),
            heard: Heard {
                words: self.desk.queue().heard(),
                at: Instant::now(),
            },
            guarded: None,
            look: None,
            is_admitted: false,
            has_crashed: false,
            run,
            errand,
        });
        if let Some(outcome) = self.take_up(host) {
            self.finish(host, outcome);
        }
    }

    /// Всё, что проверяют перед тем, как звать помощника. `Some` — писать не будут, и это итог работы.
    fn take_up(&mut self, host: &Host) -> Option<Outcome> {
        let carried = self.carried.as_ref()?;
        let enlisted = &carried.errand.enlisted;
        self.origins.is_begun(enlisted.id(), carried.run.id());
        let should_stop = || carried.run.should_stop();
        // Право отозвали или работу отменили, пока её доставали из очереди.
        if should_stop() || !carried.attempt.settle(&should_stop) {
            return Some(Outcome::Stopped);
        }
        // Пока работа ждала, папка могла исчезнуть, а файл на её месте — стать исходником. Диск читают в своём потоке: молчащая
        // сетевая папка не должна держать этот. Версию проекта запоминают до чтения.
        let snapshot = Arc::clone(enlisted.snapshot());
        let place: PlaceCheck = Box::new(move || snapshot.check_place());
        let now = (host.project_turn(), host.revision());
        self.carried.as_mut()?.guarded = Some(now);
        self.start_look(host, Purpose::Admission, Some(place));
        None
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
