//! Действие `export.video`: видео в файл работой ядра.
//!
//! Пишет его тот же помощник, что и по кнопке в окне, и очередь у них общая ([`ExportDesk`]): видеоблок у видеокарты один.
//! Работа ядра здесь — вторая сторона той же задачи: по ней клиент видит ход, отменяет и узнаёт итог. Версия документа
//! закреплена в тот миг, когда попросили: правки, вышедшие позже, в файл не попадут.
use super::{
    input,
    workshop::{Kit, Workshop},
};
use crate::{
    export::{
        Attempt, ExportAudio, ExportCodec, ExportDesk, ExportFormat, ExportJobId, ExportPhase,
        ExportQuality, ExportRequest, ExportValidationError, NoSuchFormat, lost_sources,
    },
    helper_channel::HelperFailure,
    model::{
        ids::{ClipId, MediaId},
        project::{Project, SequenceId},
        time::{Time, TimeRange},
    },
    plan::PlaybackPlan,
    project_file::unresolved_sources,
    refusal::EngineRefusal,
};
use kernel::{
    Acted, Actions, Asked, Errand, Host, JobOrder, JobRun, Outcome, Report, ResultIs, Waker,
    WeakHost, WhenClientLeaves, reasons,
};
use media_engine::{
    export::{FolderMark, IfTaken, Publishing},
    reshape::SpareSpace,
};
use operations::{
    Access,
    wire::{
        Around,
        ids::Numbered as _,
        media::{FrameRate, FrameSize},
        time::Span,
    },
};
use property::Id;
use protocol::{
    ActsOn, Capability, CapabilityKind, FormatId, HistoryEffect, InputVersions, JobInput, Priority,
    Refusal, RefusalCode, Revision, Right, Value, VariantId,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashSet,
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

pub const EXPORT: &str = "export.video";

/// Как часто смотреть на идущий экспорт. Не настройка: это задержка между словом помощника и рассказом о нём. Как часто клиентам
/// говорят о ходе, решает `progress_milliseconds` раздела `[clients]`, а такой задержки отмены человек не замечает. Каждый взгляд —
/// чтение одного канала под коротким замком.
const LOOKS_EVERY: Duration = Duration::from_millis(50);
/// Сколько ждать звонка ядра, когда экспортов нет. Новая работа будит раньше.
const ASLEEP: Duration = Duration::from_secs(3_600);

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExportInput {
    /// Полный путь к файлу. Контейнер узнают по имени: .mp4, .mov или .mkv.
    path: String,
    #[serde(default)]
    if_exists: IfExists,
    #[serde(default = "main_variant")]
    variant: VariantId,
    /// Отрезок главного монтажа. Не назван — весь.
    #[serde(default)]
    range: Option<Span>,
    /// Формат кадра проекта. Не назван — основной.
    #[serde(default)]
    frame: Option<FormatId>,
    /// Размер видео; стороны чётные. Не назван — размер кадра.
    #[serde(default)]
    size: Option<FrameSize>,
    /// Кадров в секунду. Не названо — как в проекте.
    #[serde(default)]
    frame_rate: Option<FrameRate>,
    /// Не назван — первый, который кладут в этот контейнер.
    #[serde(default)]
    codec: Option<ExportCodec>,
    #[serde(default)]
    quality: ExportQuality,
    #[serde(default)]
    sound: ExportAudio,
    #[serde(default)]
    if_shape_differs: IfShapeDiffers,
    #[serde(default)]
    if_client_leaves: IfClientLeaves,
}

/// Что делать, если такой файл уже есть.
#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum IfExists {
    #[default]
    Refuse,
    Replace,
}

/// Чем занять место, если пропорции видео другие, чем у кадра.
#[derive(Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum IfShapeDiffers {
    /// Добавить полосы.
    #[default]
    Bars,
    /// Обрезать лишнее.
    Crop,
}

/// Что делать с работой, когда заказавшая её программа отключилась.
#[derive(Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum IfClientLeaves {
    #[default]
    Stop,
    /// Дописать файл и без неё.
    Finish,
}

const fn main_variant() -> VariantId {
    VariantId(1)
}

/// Всё, что нужно, чтобы записать видео: работа ядра несёт это к исполнителю.
struct VideoErrand {
    request: ExportRequest,
    project: Project,
    kit: Kit,
    revision: Revision,
    underway: Underway,
}

/// Знак того, что заказанное видео ещё не кончилось: ждёт в ядре, ждёт в очереди или пишется. Живёт, пока жива хоть одна
/// копия, поэтому забыть его снять нельзя.
#[derive(Clone, Default)]
struct Underway(Arc<()>);

/// Действие `export.video`: порт, которого ядро просит о нём.
pub struct ExportActions {
    /// Порт живёт внутри сессии, поэтому держать её сам не может.
    host: OnceLock<WeakHost>,
    workshop: Arc<dyn Workshop>,
    desk: ExportDesk,
    /// Образец: лишние копии — у заказанных видео.
    underway: Underway,
}

impl ExportActions {
    pub fn new(workshop: Arc<dyn Workshop>, desk: ExportDesk) -> Self {
        Self {
            host: OnceLock::new(),
            workshop,
            desk,
            underway: Underway::default(),
        }
    }

    /// Есть ли заказанное видео, которое ещё не дописано и не отменено.
    pub fn has_orders(&self) -> bool {
        Arc::strong_count(&self.underway.0) > 1
    }

    /// Сессия появляется позже своих портов.
    pub fn serve(&self, host: &Host) {
        // Второй сессии у порта не бывает.
        let _ = self.host.set(host.weak());
    }

    fn order(&self, asked: &Asked, input: ExportInput) -> Result<JobOrder, Refusal> {
        let output = asked.real(&input.path).map(kernel::RealPath::as_path);
        let output = output.ok_or_else(|| Refusal::new(RefusalCode::Forbidden).in_field("path"))?;
        let publishing = Publishing {
            if_taken: match input.if_exists {
                IfExists::Refuse => IfTaken::Refuse,
                IfExists::Replace => IfTaken::Replace,
            },
            folder: Some(folder_of(output)?),
        };
        let host = self.host.get().and_then(WeakHost::upgrade);
        let host = host.ok_or_else(|| Refusal::new(RefusalCode::Unavailable))?;
        // Ветку берут у ядра, а не из входа ещё раз: права проверены именно в ней. И заменить файл разрешили этому проекту, а не тому, который
        // могли открыть с тех пор.
        let frozen = host.frozen(asked.project, asked.variant)?;
        let leaves = input.if_client_leaves;
        // В файл уходит весь проект, а не содержимое составного клипа, как и в окне.
        let root = frozen.document.opened_at(SequenceId::Root);
        let root = root.map_err(|_| Refusal::new(RefusalCode::NotFound))?;
        let names = input::no_names();
        let around = Around::new(&root, &names, &frozen.knowledge);
        let request = request_of((output, publishing), input, &around)?;
        let project = match request.frame {
            Some(frame) => root.in_format(frame, &frozen.knowledge),
            None => Some(root),
        };
        let project =
            project.ok_or_else(|| Refusal::new(RefusalCode::NotFound).in_field("frame"))?;
        let checked = self.desk.queue().check(&request, &project);
        checked.map_err(|error| not_startable(&error))?;
        check_sources(&project, request.range)?;
        Ok(JobOrder {
            input: Some(JobInput {
                variant: frozen.variant,
                revision: frozen.revision,
            }),
            when_client_leaves: match leaves {
                IfClientLeaves::Stop => WhenClientLeaves::Stop,
                IfClientLeaves::Finish => WhenClientLeaves::Finish,
            },
            // Файл записан, какой бы проект ни был открыт теперь.
            result: ResultIs::OnItsOwn,
            errand: Some(Errand::new(VideoErrand {
                request,
                project,
                kit: self.workshop.kit()?,
                revision: frozen.revision,
                underway: self.underway.clone(),
            })),
            ..JobOrder::new(EXPORT, Priority::Background)
        })
    }
}

/// Папка, в которую ядро разрешило писать, какой она была в миг просьбы. Пока видео ждёт своей очереди и пишется, на её месте
/// может оказаться другая.
fn folder_of(output: &Path) -> Result<FolderMark, Refusal> {
    let folder = output.parent().unwrap_or(output);
    FolderMark::of(folder).map_err(|error| {
        let reason = match error.kind() {
            std::io::ErrorKind::NotFound => reasons::EXPORT_NO_FOLDER,
            _ => reasons::EXPORT_FOLDER_CHANGED,
        };
        not_here(reason).in_field("path")
    })
}

fn request_of(
    (output, publishing): (&Path, Publishing),
    input: ExportInput,
    around: &Around<'_>,
) -> Result<ExportRequest, Refusal> {
    let project = around.project;
    let format = ExportFormat::for_file(output, input.codec).map_err(|why| match why {
        NoSuchFormat::Container => not_here(reasons::EXPORT_WRONG_EXTENSION).in_field("path"),
        NoSuchFormat::Codec => not_here(reasons::EXPORT_CODEC).in_field("codec"),
    })?;
    let unknown_frame = || Refusal::new(RefusalCode::NotFound).in_field("frame");
    let frame = match &input.frame {
        Some(frame) => Some(Id::new(frame.as_str()).ok_or_else(unknown_frame)?),
        None => None,
    };
    let range = match input.range {
        Some(range) => input::field(range, around, "range")?,
        None => TimeRange::new(Time::ZERO, project.content_duration())
            .map_err(|_| not_here(reasons::EXPORT_OUTSIDE))?,
    };
    let settings = project.settings();
    let frame_size = match (input.size, frame) {
        (Some(size), _) => input::field(size, around, "size")?,
        (None, None) => settings.material_frame(),
        (None, Some(frame)) => project
            .formats()
            .get(frame)
            .map(|format| format.size())
            .ok_or_else(unknown_frame)?,
    };
    let frame_rate = match input.frame_rate {
        Some(rate) => input::field(rate, around, "frame_rate")?,
        None => settings.frame_rate(),
    };
    Ok(ExportRequest {
        output: output.to_owned(),
        publishing,
        range,
        frame_size,
        frame_rate,
        format,
        quality: input.quality,
        audio: input.sound,
        spare: match input.if_shape_differs {
            IfShapeDiffers::Bars => SpareSpace::Bars,
            IfShapeDiffers::Crop => SpareSpace::Crop,
        },
        row: None,
        frame,
    })
}

/// Потерянный файл в готовом видео недопустим. Помощник откажет и сам, но узнать об этом лучше до очереди.
fn check_sources(project: &Project, range: TimeRange) -> Result<(), Refusal> {
    let offline: HashSet<MediaId> = unresolved_sources(project).into_iter().collect();
    if offline.is_empty() {
        return Ok(());
    }
    // Проект, который не собирается, назовёт сам помощник.
    let Ok(plan) = PlaybackPlan::snapshot(project) else {
        return Ok(());
    };
    match lost_sources(project, &plan, range, &offline).len() {
        0 => Ok(()),
        count => Err(not_here(reasons::EXPORT_LOST_FILES).with("count", count)),
    }
}

impl Actions for ExportActions {
    fn list(&self) -> Vec<Capability> {
        vec![Capability {
            id: EXPORT.to_owned(),
            kind: CapabilityKind::Job,
            summary: "Выводит видео в файл. Версия проекта закреплена в миг просьбы; ход, отмена и итог — у работы, номер \
                      которой приходит в ответе. Пока пишется один файл, остальные ждут."
                .to_owned(),
            input: input::schema_of::<ExportInput>(),
            output: json!({
                "type": "object",
                "properties": { "job": { "type": "integer" } },
                "required": ["job"],
            }),
            rights: vec![Right::Export, Right::WriteFiles],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            can_cancel: true,
            refusals: [
                reasons::PROJECT_REPLACED,
                reasons::CARD_NOT_OPENED,
                reasons::FILE_EXISTS,
                reasons::EXPORT_WRONG_EXTENSION,
                reasons::EXPORT_CODEC,
                reasons::EXPORT_LOST_FILES,
                reasons::EXPORT_OUTSIDE,
                reasons::EXPORT_ODD_SIZE,
                reasons::EXPORT_NO_FOLDER,
                reasons::EXPORT_FOLDER_CHANGED,
                reasons::EXPORT_OVER_SOURCE,
                reasons::EXPORT_SAME_FILE,
                reasons::EXPORT_FAILED,
            ]
            .map(str::to_owned)
            .to_vec(),
        }]
    }

    fn ready(&self, _: &str) -> Result<(), Refusal> {
        self.workshop.ready()
    }

    fn variant_of(&self, _: &str, input: &Value) -> Option<VariantId> {
        let input = input::read::<ExportInput>(input).ok()?;
        Some(input.variant)
    }

    fn access(&self, _: &str, input: &Value) -> Result<Vec<Access>, Refusal> {
        Ok(vec![Access {
            right: Right::WriteFiles,
            path: Some(input::read::<ExportInput>(input)?.path),
        }])
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        if action != EXPORT {
            return Err(
                Refusal::new(RefusalCode::UnknownOperation).because(reasons::ACTION_UNKNOWN)
            );
        }
        let order = self.order(asked, input::read(input)?)?;
        Ok(Acted::Ordered(Box::new(order)))
    }
}

fn not_here(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere).because(reason)
}

fn not_startable(error: &ExportValidationError) -> Refusal {
    match error {
        ExportValidationError::MissingFileName => {
            not_here(reasons::EXPORT_WRONG_EXTENSION).in_field("path")
        }
        ExportValidationError::RangeOutsideDocument => {
            not_here(reasons::EXPORT_OUTSIDE).in_field("range")
        }
        ExportValidationError::OddFrameSize => not_here(reasons::EXPORT_ODD_SIZE).in_field("size"),
        ExportValidationError::MissingFolder => {
            not_here(reasons::EXPORT_NO_FOLDER).in_field("path")
        }
        ExportValidationError::WouldReplaceSource => {
            not_here(reasons::EXPORT_OVER_SOURCE).in_field("path")
        }
        ExportValidationError::AlreadyExporting => {
            not_here(reasons::EXPORT_SAME_FILE).in_field("path")
        }
        ExportValidationError::PlaceTaken => not_here(reasons::FILE_EXISTS).in_field("path"),
        ExportValidationError::FolderChanged => {
            not_here(reasons::EXPORT_FOLDER_CHANGED).in_field("path")
        }
    }
}

/// Кому показывать законченное.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finished {
    /// Окну: экспорт чужой программы человек видит в своём списке.
    StaysListed,
    /// Никому: службе без окна список не нужен.
    IsForgotten,
}

/// Поток, который переносит экспорты клиентов из очереди ядра в общую и рассказывает ядру, как они идут.
pub struct ExportWorker {
    is_over: Arc<AtomicBool>,
    waker: Waker,
    thread: Option<JoinHandle<()>>,
}

impl ExportWorker {
    pub fn start(host: &Host, desk: ExportDesk, finished: Finished) -> std::io::Result<Self> {
        let mut ear = host.ear_for_executors(&[EXPORT]);
        let waker = ear.waker();
        let is_over = Arc::<AtomicBool>::default();
        let mut carrier = Carrier {
            host: host.weak(),
            desk,
            finished,
            carried: None,
        };
        let should_leave = Arc::clone(&is_over);
        let thread = std::thread::Builder::new()
            .name("client-exports".into())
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
            eprintln!("Поток экспорта для клиентов упал");
        }
    }
}

/// Экспорт, который сейчас и в ядре, и в общей очереди.
struct Carried {
    run: JobRun,
    export: ExportJobId,
    /// Именно та попытка, которую заказал клиент: в окне задачу могут запустить снова.
    attempt: Attempt,
    revision: Revision,
    _underway: Underway,
}

struct Carrier {
    host: WeakHost,
    desk: ExportDesk,
    finished: Finished,
    carried: Option<Carried>,
}

impl Carrier {
    /// Один шаг. Отвечает, сколько можно спать; `None` — сессии больше нет.
    fn step(&mut self) -> Option<Duration> {
        let host = self.host.upgrade()?;
        let Some(carried) = self.carried.take() else {
            // Пока пишется файл окна, работа клиента честно стоит в очереди ядра.
            // Двигают её и отсюда: свёрнутое окно за своей очередью не следит.
            let is_taken = {
                let mut queue = self.desk.queue();
                queue.advance();
                queue.has_work()
            };
            if is_taken {
                return Some(LOOKS_EVERY);
            }
            let Some(run) = host.start_next_job(&[EXPORT]) else {
                return Some(ASLEEP);
            };
            self.begin(&host, run);
            return Some(Duration::ZERO);
        };
        {
            let mut queue = self.desk.queue();
            if carried.run.should_stop() {
                queue.cancel_attempt(&carried.attempt);
            }
            queue.advance();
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
                let output = json!({ "revision": carried.revision });
                Some(Outcome::Done(Some(output)))
            }
            ExportPhase::Failed(reason) => {
                self.tell_the_owner(&reason);
                Some(Outcome::Failed(not_written(&reason)))
            }
            ExportPhase::Cancelled => Some(Outcome::Stopped),
        };
        let Some(outcome) = outcome else {
            self.carried = Some(carried);
            return Some(LOOKS_EVERY);
        };
        if self.finished == Finished::IsForgotten {
            self.desk.queue().forget(carried.export);
        }
        // Файл уже лежит на месте, и опоздать этому итогу некуда.
        let _ = host.finish_job(carried.run, outcome, &InputVersions::new());
        Some(Duration::ZERO)
    }

    /// Подробности провала — владельцу, а не заказчику: в них бывают пути и имена чужих файлов. У окна для этого есть список, а
    /// служба пишет в свой терминал и в чёрный ящик: журнал помощника туда не попадает.
    fn tell_the_owner(&self, reason: &HelperFailure) {
        if self.finished != Finished::IsForgotten {
            return;
        }
        eprintln!("Видео для клиента не записалось: {reason:?}");
        trace::event(&media_engine::journal::EXPORT_FAILED)
            .about(trace::JobId::fresh())
            .send();
    }

    fn begin(&mut self, host: &Host, mut run: JobRun) {
        let errand = run.take_errand().and_then(Errand::open::<VideoErrand>);
        let Some(errand) = errand else {
            // Такую работу завёл не [`ExportActions`]: писать нечего.
            let _ = host.finish_job(run, Outcome::Failed(failed()), &InputVersions::new());
            return;
        };
        let VideoErrand {
            request,
            project,
            kit,
            revision,
            underway,
        } = &*errand;
        if run.should_stop() {
            // Право отозвали или работу отменили, пока её доставали из очереди.
            let _ = host.finish_job(run, Outcome::Stopped, &InputVersions::new());
            return;
        }
        let submitted =
            self.desk
                .queue()
                .submit_watched(request.clone(), project, kit.prepared, &kit.shelves);
        match submitted {
            Ok((export, attempt)) => {
                self.carried = Some(Carried {
                    run,
                    export,
                    attempt,
                    revision: *revision,
                    _underway: underway.clone(),
                });
            }
            // Пока работа ждала, папка могла исчезнуть.
            Err(error) => {
                let failed = Outcome::Failed(not_startable(&error));
                let _ = host.finish_job(run, failed, &InputVersions::new());
            }
        }
    }

    fn drop_everything(&mut self) {
        if let Some(carried) = self.carried.take() {
            self.desk.queue().cancel_attempt(&carried.attempt);
        }
    }
}

/// Чем ответить заказчику. Слова помощника наружу не идут: в них пути, имена исходников и подробности системы.
fn not_written(reason: &HelperFailure) -> Refusal {
    match reason {
        HelperFailure::Engine(EngineRefusal::PlaceTaken { .. }) => {
            not_startable(&ExportValidationError::PlaceTaken)
        }
        HelperFailure::Engine(EngineRefusal::FolderChanged) => {
            not_startable(&ExportValidationError::FolderChanged)
        }
        other => {
            let failed = match other.name() {
                Some(why) => failed().with("why", why),
                None => failed(),
            };
            match other {
                // Имени клипа чужой программе не называют, а по номеру она его найдёт.
                HelperFailure::Engine(
                    EngineRefusal::NotCutOut {
                        number: Some(number),
                        ..
                    }
                    | EngineRefusal::NotCovered {
                        number: Some(number),
                        ..
                    },
                ) => failed.with("clip", ClipId::from_value(*number).name()),
                _ => failed,
            }
        }
    }
}

fn failed() -> Refusal {
    Refusal::new(RefusalCode::Failed).because(reasons::EXPORT_FAILED)
}
