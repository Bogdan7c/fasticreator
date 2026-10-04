//! Контракт simulated export: параметры, capabilities и очередь задач.
//!
//! Этот модуль намеренно не знает про egui и не пишет видеофайлы. Он владеет снимком
//! документа, состоянием каждой задачи и сопоставлением событий `MediaService`; настоящий
//! encoder позднее сможет заменить только provider/capabilities, не переписывая UI.

use crate::editor::DocumentRevision;
use crate::media::capability::{Capability, UnavailableReason};
use crate::media::{
    CancelError, MediaClock, MediaEvent, MediaFailure, MediaIntent, MediaService, RequestId,
    SubmitError, TaskWork,
};
use crate::model::project::Project;
use crate::model::settings::{FrameRate, FrameSize};
use crate::model::time::TimeRange;

/// Контейнер, который объявил export provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportContainer {
    /// Контейнер MP4.
    Mp4,
    /// Контейнер WebM.
    WebM,
}

impl ExportContainer {
    /// Короткая подпись для UI; сам UI не угадывает список контейнеров.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4",
            Self::WebM => "WebM",
        }
    }
}

/// Видеокодек, совместимость которого объявляется вместе с контейнером.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportCodec {
    /// H.264 для профиля mock-provider.
    H264,
    /// VP9 для профиля mock-provider.
    Vp9,
}

impl ExportCodec {
    /// Подпись codec для UI.
    pub const fn label(self) -> &'static str {
        match self {
            Self::H264 => "H.264",
            Self::Vp9 => "VP9",
        }
    }
}

/// Качество вывода; допустимые значения задаёт profile capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportQuality {
    /// Быстрый черновой mock-проход.
    Draft,
    /// Обычный mock-проход.
    Standard,
    /// Максимальное качество, которое объявил provider.
    High,
}

impl ExportQuality {
    /// Подпись качества для UI.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Draft",
            Self::Standard => "Standard",
            Self::High => "High",
        }
    }
}

/// Явный выбор обработки звука.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportAudio {
    /// Звук включён в итог задачи.
    Include,
    /// Звук намеренно выключен.
    Muted,
}

impl ExportAudio {
    /// Подпись для UI.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Include => "Include audio",
            Self::Muted => "Mute audio",
        }
    }
}

/// Одна честно заявленная комбинация container и codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportFormat {
    container: ExportContainer,
    codec: ExportCodec,
}

impl ExportFormat {
    /// Собираем комбинацию, которую потом проверят capabilities.
    pub const fn new(container: ExportContainer, codec: ExportCodec) -> Self {
        Self { container, codec }
    }

    /// Контейнер комбинации.
    pub const fn container(self) -> ExportContainer {
        self.container
    }

    /// Видеокодек комбинации.
    pub const fn codec(self) -> ExportCodec {
        self.codec
    }

    /// Человеческая подпись без знания UI о вариантах.
    pub fn label(self) -> String {
        format!("{} / {}", self.container().label(), self.codec().label())
    }
}

/// Описание одной capability-пары: UI может выбрать только этот format и эти quality.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportProfile {
    format: ExportFormat,
    qualities: Vec<ExportQuality>,
}

impl ExportProfile {
    /// Собираем capability provider-а, не давая UI подменять её список.
    pub fn new(format: ExportFormat, qualities: Vec<ExportQuality>) -> Self {
        Self { format, qualities }
    }

    /// Объявленная пара container/codec.
    pub const fn format(&self) -> ExportFormat {
        self.format
    }

    /// Качества для этой конкретной пары.
    pub fn qualities(&self) -> &[ExportQuality] {
        &self.qualities
    }
}

/// Возможности export provider-а, отдельные от общих возможностей media service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportCapabilities {
    /// Реальный encoder доступен или честно отсутствует.
    production: Capability,
    /// Simulation доступна только у явно названного mock provider-а.
    simulation: Capability,
    /// Набор комбинаций, который объявил provider.
    profiles: Vec<ExportProfile>,
}

impl ExportCapabilities {
    /// Capabilities штатного mock provider-а.
    ///
    /// Список здесь — данные исполнителя, а не «универсальный список кодеков» в UI.
    pub fn mock() -> Self {
        Self {
            production: Capability::Unsupported(UnavailableReason::EngineMissing),
            simulation: Capability::Supported,
            profiles: vec![
                ExportProfile::new(
                    ExportFormat::new(ExportContainer::Mp4, ExportCodec::H264),
                    vec![
                        ExportQuality::Draft,
                        ExportQuality::Standard,
                        ExportQuality::High,
                    ],
                ),
                ExportProfile::new(
                    ExportFormat::new(ExportContainer::WebM, ExportCodec::Vp9),
                    vec![ExportQuality::Draft, ExportQuality::Standard],
                ),
            ],
        }
    }

    /// Статус настоящего кодировщика.
    pub const fn production(&self) -> Capability {
        self.production
    }

    /// Статус simulation provider-а.
    pub const fn simulation(&self) -> Capability {
        self.simulation
    }

    /// Профили, из которых UI строит selectors.
    pub fn profiles(&self) -> &[ExportProfile] {
        &self.profiles
    }

    /// Проверяем именно пару и качество: валидировать по отдельным спискам недостаточно.
    pub fn supports(&self, format: ExportFormat, quality: ExportQuality) -> bool {
        self.profiles
            .iter()
            .any(|profile| profile.format == format && profile.qualities.contains(&quality))
    }
}

/// Параметры одной export simulation, собранные и проверяемые до постановки задачи.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportRequest {
    output_path: String,
    range: TimeRange,
    frame_size: FrameSize,
    frame_rate: FrameRate,
    format: ExportFormat,
    quality: ExportQuality,
    audio: ExportAudio,
}

impl ExportRequest {
    /// Собираем intent без обращения к документу или provider-у.
    pub fn new(
        output_path: String,
        range: TimeRange,
        frame_size: FrameSize,
        frame_rate: FrameRate,
        format: ExportFormat,
        quality: ExportQuality,
        audio: ExportAudio,
    ) -> Self {
        Self {
            output_path,
            range,
            frame_size,
            frame_rate,
            format,
            quality,
            audio,
        }
    }

    /// Путь результата ровно в том виде, в котором его ввёл пользователь.
    pub fn output_path(&self) -> &str {
        &self.output_path
    }

    /// Неизменяемый диапазон документа.
    pub const fn range(&self) -> TimeRange {
        self.range
    }

    /// Размер выводимого кадра.
    pub const fn frame_size(&self) -> FrameSize {
        self.frame_size
    }

    /// Точная частота выводимого кадра.
    pub const fn frame_rate(&self) -> FrameRate {
        self.frame_rate
    }

    /// Выбранная provider capability-пара.
    pub const fn format(&self) -> ExportFormat {
        self.format
    }

    /// Выбранное качество.
    pub const fn quality(&self) -> ExportQuality {
        self.quality
    }

    /// Режим аудио.
    pub const fn audio(&self) -> ExportAudio {
        self.audio
    }

    /// Проверяем ввод до запуска: ни очередь, ни provider не получают заведомо неверные данные.
    pub fn validate(
        &self,
        capabilities: &ExportCapabilities,
        document_duration: crate::model::time::Time,
    ) -> Result<(), ExportValidationError> {
        if self.output_path.trim().is_empty() {
            return Err(ExportValidationError::MissingOutputPath);
        }
        if self.range.end() > document_duration {
            return Err(ExportValidationError::RangeOutsideDocument);
        }
        if !capabilities.supports(self.format, self.quality) {
            return Err(ExportValidationError::UnsupportedFormat);
        }
        Ok(())
    }
}

/// Причина, по которой форма export не может попасть в очередь.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportValidationError {
    /// Имя или путь результата не введены.
    MissingOutputPath,
    /// Пользователь выбрал диапазон за пределами известной последовательности.
    RangeOutsideDocument,
    /// Пара container/codec/quality не была объявлена provider-ом.
    UnsupportedFormat,
}

/// Неизменяемый снимок, который получит каждая задача export.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportSnapshot {
    project: Project,
    revision: DocumentRevision,
    request: ExportRequest,
}

impl ExportSnapshot {
    fn new(project: &Project, revision: DocumentRevision, request: ExportRequest) -> Self {
        Self {
            project: project.clone(),
            revision,
            request,
        }
    }

    /// Ревизия, на которой пользователь запустил задачу.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Параметры конкретного запуска.
    pub fn request(&self) -> &ExportRequest {
        &self.request
    }

    /// Документ доступен только на чтение будущему encoder-адаптеру и тестам инварианта снимка.
    pub fn project(&self) -> &Project {
        &self.project
    }
}

/// Устойчивый адрес export job в пределах сессии приложения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ExportJobId(u64);

impl ExportJobId {
    /// Число только для UI-id и тестовых сообщений; UI не использует индекс строки.
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Внешне наблюдаемая фаза фоновой задачи.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportPhase {
    /// Снимок создан, но очередь ещё не передала его executor-у.
    Queued,
    /// Executor считает работу и может слать progress.
    Running,
    /// Пользователь попросил отмену и ждёт `MediaEvent::Cancelled`.
    Cancelling,
    /// Executor подтвердил обычное завершение.
    Succeeded,
    /// Executor вернул ошибку.
    Failed(MediaFailure),
    /// Executor подтвердил отмену или очередь сняла ещё не отправленную работу.
    Cancelled,
}

/// Один job вместе со снимком; никакая следующая правка документа его не меняет.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportJob {
    id: ExportJobId,
    snapshot: ExportSnapshot,
    phase: ExportPhase,
    request: Option<RequestId>,
    progress: Option<(u32, u32)>,
}

impl ExportJob {
    /// Устойчивый адрес job.
    pub const fn id(&self) -> ExportJobId {
        self.id
    }

    /// Снимок, который привязан к job навсегда.
    pub fn snapshot(&self) -> &ExportSnapshot {
        &self.snapshot
    }

    /// Текущая фаза без доступа к полям хранения.
    pub const fn phase(&self) -> ExportPhase {
        self.phase
    }

    /// Последний подтверждённый прогресс executor-а.
    pub const fn progress(&self) -> Option<(u32, u32)> {
        self.progress
    }
}

/// Причина честного отказа запустить simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportStartError {
    /// Форма параметров неверна.
    Validation(ExportValidationError),
    /// Mock simulation provider выключен.
    SimulationUnavailable(UnavailableReason),
    /// Общая очередь media service отказала в постановке.
    Submit(SubmitError),
}

/// Причина, по которой отмену нельзя отправить executor-у.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportCancelError {
    /// Job уже отсутствует либо закрыт.
    NotRunning,
    /// Service больше не знает request: он мог закрыться в этом же кадре.
    Service(CancelError),
}

/// Очередь export tasks: единственный владелец их snapshot, phase и request mapping.
#[derive(Debug, Clone)]
pub struct ExportQueue {
    capabilities: ExportCapabilities,
    jobs: Vec<ExportJob>,
    next_id: u64,
}

impl ExportQueue {
    /// Создаём очередь c явно переданными provider capabilities.
    pub fn new(capabilities: ExportCapabilities) -> Self {
        Self {
            capabilities,
            jobs: Vec::new(),
            next_id: 1,
        }
    }

    /// Capabilities нужны диалогу, но не дают ему права менять очередь.
    pub fn capabilities(&self) -> &ExportCapabilities {
        &self.capabilities
    }

    /// Все задачи по порядку запуска; адресация всё равно идёт `ExportJobId`.
    pub fn jobs(&self) -> &[ExportJob] {
        &self.jobs
    }

    /// Создаём именно simulated задачу. Production здесь намеренно отсутствует.
    pub fn start_simulation(
        &mut self,
        request: ExportRequest,
        project: &Project,
        revision: DocumentRevision,
        media: &mut MediaService,
        now: MediaClock,
    ) -> Result<ExportJobId, ExportStartError> {
        request
            .validate(&self.capabilities, project.content_duration())
            .map_err(ExportStartError::Validation)?;
        let Capability::Supported = self.capabilities.simulation() else {
            let Capability::Unsupported(reason) = self.capabilities.simulation() else {
                unreachable!("capability is either supported or unsupported");
            };
            return Err(ExportStartError::SimulationUnavailable(reason));
        };
        let id = ExportJobId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        self.jobs.push(ExportJob {
            id,
            snapshot: ExportSnapshot::new(project, revision, request),
            phase: ExportPhase::Queued,
            request: None,
            progress: None,
        });
        // Неподдержанная/переполненная служба не оставляет phantom queued job: пользователь
        // получил явный отказ, значит повторит запуск только после изменения условий.
        if let Err(error) = self.dispatch_next(media, now) {
            self.jobs.retain(|job| job.id != id);
            return Err(error);
        }
        Ok(id)
    }

    /// Повторяет уже завершившуюся неуспехом задачу с тем же immutable snapshot.
    pub fn retry(
        &mut self,
        id: ExportJobId,
        media: &mut MediaService,
        now: MediaClock,
    ) -> Result<(), ExportStartError> {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return Ok(());
        };
        if !matches!(job.phase, ExportPhase::Failed(_) | ExportPhase::Cancelled) {
            return Ok(());
        }
        let previous_phase = job.phase;
        job.phase = ExportPhase::Queued;
        job.request = None;
        job.progress = None;
        if let Err(error) = self.dispatch_next(media, now) {
            // Service отказала до нового request: сохраняем честный terminal state и Retry.
            if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
                job.phase = previous_phase;
            }
            return Err(error);
        }
        Ok(())
    }

    /// Просим остановить только реально запущенный job; успех появится лишь после события.
    pub fn request_cancel(
        &mut self,
        id: ExportJobId,
        media: &mut MediaService,
        now: MediaClock,
    ) -> Result<(), ExportCancelError> {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return Err(ExportCancelError::NotRunning);
        };
        let Some(request) = job.request else {
            return Err(ExportCancelError::NotRunning);
        };
        if !matches!(job.phase, ExportPhase::Running) {
            return Err(ExportCancelError::NotRunning);
        }
        media
            .cancel(request, now)
            .map_err(ExportCancelError::Service)?;
        job.phase = ExportPhase::Cancelling;
        Ok(())
    }

    /// Принимаем event только если он адресован активному job; все остальные consumers свободны.
    pub fn follow_event(
        &mut self,
        event: &MediaEvent,
        media: &mut MediaService,
        now: MediaClock,
    ) -> bool {
        let request = event.request();
        let Some(position) = self
            .jobs
            .iter()
            .position(|job| job.request == Some(request))
        else {
            return false;
        };
        let job = &mut self.jobs[position];
        let closed = match event {
            MediaEvent::Progress { done, total, .. }
                if matches!(job.phase, ExportPhase::Running) =>
            {
                job.progress = Some((*done, *total));
                false
            }
            MediaEvent::TaskFinished { .. } if matches!(job.phase, ExportPhase::Running) => {
                job.phase = ExportPhase::Succeeded;
                job.request = None;
                true
            }
            MediaEvent::Failed { error, .. }
                if matches!(job.phase, ExportPhase::Running | ExportPhase::Cancelling) =>
            {
                job.phase = ExportPhase::Failed(*error);
                job.request = None;
                true
            }
            MediaEvent::Cancelled { .. }
                if matches!(job.phase, ExportPhase::Running | ExportPhase::Cancelling) =>
            {
                job.phase = ExportPhase::Cancelled;
                job.request = None;
                true
            }
            // Поздний progress/final для закрытого job не меняет состояние и не становится успехом.
            _ => false,
        };
        if closed {
            // Следующий snapshot запускается только после terminal confirmation предыдущего.
            let _ = self.dispatch_next(media, now);
        }
        true
    }

    /// Есть ли запущенная или ожидающая export работа, которой нужен следующий UI frame.
    pub fn has_work(&self) -> bool {
        self.jobs.iter().any(|job| {
            matches!(
                job.phase,
                ExportPhase::Queued | ExportPhase::Running | ExportPhase::Cancelling
            )
        })
    }

    /// Закрываем snapshot-ы при полной замене проекта.
    ///
    /// `MediaService::begin_session` уже посылает executor-у `SessionReplaced`, но его terminal
    /// event намеренно отбрасывается как stale. Очередь должна снять собственный request mapping,
    /// иначе UI в новом проекте вечно рисовал бы работу прошлого документа.
    pub fn cancel_for_session_replacement(&mut self) {
        for job in &mut self.jobs {
            if matches!(
                job.phase,
                ExportPhase::Queued | ExportPhase::Running | ExportPhase::Cancelling
            ) {
                job.phase = ExportPhase::Cancelled;
                job.request = None;
            }
        }
    }

    /// Передаём ровно одну queued job provider-у: mock и будущий encoder не конкурируют за RAM.
    fn dispatch_next(
        &mut self,
        media: &mut MediaService,
        now: MediaClock,
    ) -> Result<(), ExportStartError> {
        if self
            .jobs
            .iter()
            .any(|job| matches!(job.phase, ExportPhase::Running | ExportPhase::Cancelling))
        {
            return Ok(());
        }
        let Some(job) = self
            .jobs
            .iter_mut()
            .find(|job| matches!(job.phase, ExportPhase::Queued))
        else {
            return Ok(());
        };
        // Unit count относится к snapshot range: UI не выдаёт пиксели за реальное кодирование.
        let frame_count = job
            .snapshot
            .request
            .frame_rate()
            .frame_index_at(job.snapshot.request.range().duration())
            .clamp(1, u64::from(u32::MAX));
        let request = media
            .submit(
                MediaIntent::LongTask {
                    work: TaskWork::of_units(frame_count as u32),
                },
                now,
            )
            .map_err(ExportStartError::Submit)?;
        job.request = Some(request);
        job.phase = ExportPhase::Running;
        Ok(())
    }
}

impl Default for ExportQueue {
    fn default() -> Self {
        Self::new(ExportCapabilities::mock())
    }
}

#[cfg(test)]
mod tests {
    use crate::media::capability::{MediaCapabilities, MediaFeature};
    use crate::media::mock::MockOutcome;
    use crate::media::{MockMediaProvider, MockScenario};
    use crate::model::fixtures::{Fixture, FixtureId};
    use crate::model::settings::ProjectSettings;
    use crate::model::time::{Time, TimeRange};

    use super::*;

    fn demo_project() -> Project {
        Fixture::load(FixtureId::Demo).into_project()
    }

    fn valid_request(project: &Project) -> ExportRequest {
        let settings = project.settings();
        ExportRequest::new(
            "result.mp4".to_owned(),
            TimeRange::new(Time::ZERO, project.content_duration()).unwrap(),
            settings.frame_size(),
            settings.frame_rate(),
            ExportFormat::new(ExportContainer::Mp4, ExportCodec::H264),
            ExportQuality::Standard,
            ExportAudio::Include,
        )
    }

    #[test]
    fn validation_rejects_missing_output_and_unsupported_profile_before_queue() {
        let project = demo_project();
        let settings = ProjectSettings::default();
        let invalid = ExportRequest::new(
            "  ".to_owned(),
            TimeRange::new(Time::ZERO, project.content_duration()).unwrap(),
            settings.frame_size(),
            settings.frame_rate(),
            ExportFormat::new(ExportContainer::WebM, ExportCodec::Vp9),
            ExportQuality::High,
            ExportAudio::Include,
        );
        assert_eq!(
            invalid.validate(&ExportCapabilities::mock(), project.content_duration()),
            Err(ExportValidationError::MissingOutputPath)
        );
        assert!(!ExportCapabilities::mock().supports(
            ExportFormat::new(ExportContainer::WebM, ExportCodec::Vp9),
            ExportQuality::High
        ));
    }

    #[test]
    fn snapshot_survives_later_document_change_and_late_progress_is_ignored() {
        let project = demo_project();
        let original = project.clone();
        let mut service =
            MediaService::new(Box::new(MockMediaProvider::new(MockScenario::default())));
        let mut queue = ExportQueue::default();
        let id = queue
            .start_simulation(
                valid_request(&project),
                &project,
                DocumentRevision::INITIAL,
                &mut service,
                MediaClock::ZERO,
            )
            .unwrap();
        assert_eq!(queue.jobs()[0].snapshot().project(), &original);
        let request = queue.jobs()[0].request.unwrap();
        queue.follow_event(
            &MediaEvent::TaskFinished { request },
            &mut service,
            MediaClock::ZERO,
        );
        assert_eq!(queue.jobs()[0].phase(), ExportPhase::Succeeded);
        queue.follow_event(
            &MediaEvent::Progress {
                request,
                done: 999,
                total: 999,
            },
            &mut service,
            MediaClock::ZERO,
        );
        assert_eq!(
            queue.jobs()[0].phase(),
            ExportPhase::Succeeded,
            "job={id:?}"
        );
        assert_eq!(queue.jobs()[0].snapshot().project(), &original);
    }

    #[test]
    fn cancellation_waits_for_executor_confirmation() {
        let project = demo_project();
        let scenario = MockScenario::default()
            .with_outcome(MediaFeature::LongTasks, MockOutcome::PendingForever);
        let mut service = MediaService::new(Box::new(MockMediaProvider::new(scenario)));
        let mut queue = ExportQueue::default();
        let id = queue
            .start_simulation(
                valid_request(&project),
                &project,
                DocumentRevision::INITIAL,
                &mut service,
                MediaClock::ZERO,
            )
            .unwrap();
        queue
            .request_cancel(id, &mut service, MediaClock::ZERO)
            .unwrap();
        assert_eq!(queue.jobs()[0].phase(), ExportPhase::Cancelling);
        let mut events = Vec::new();
        service.pump_into(MediaClock::from_secs(1.0), &mut events);
        for event in &events {
            queue.follow_event(event, &mut service, MediaClock::from_secs(1.0));
        }
        assert_eq!(queue.jobs()[0].phase(), ExportPhase::Cancelled);
    }

    #[test]
    fn mock_failure_reaches_the_job_without_creating_the_requested_video_file() {
        let project = demo_project();
        let scenario = MockScenario::default().with_outcome(
            MediaFeature::LongTasks,
            MockOutcome::Failed(MediaFailure::ProviderUnavailable),
        );
        let mut service = MediaService::new(Box::new(MockMediaProvider::new(scenario)));
        let mut queue = ExportQueue::default();
        let mut request = valid_request(&project);
        request.output_path = "/tmp/fasticut-simulation-never-writes-video.mp4".to_owned();
        let id = queue
            .start_simulation(
                request,
                &project,
                DocumentRevision::INITIAL,
                &mut service,
                MediaClock::ZERO,
            )
            .unwrap();
        let mut events = Vec::new();
        service.pump_into(MediaClock::from_secs(1.0), &mut events);
        for event in &events {
            queue.follow_event(event, &mut service, MediaClock::from_secs(1.0));
        }
        assert_eq!(
            queue.jobs()[0].phase(),
            ExportPhase::Failed(MediaFailure::ProviderUnavailable),
            "id={id:?}"
        );
        assert!(
            !std::path::Path::new("/tmp/fasticut-simulation-never-writes-video.mp4").exists(),
            "simulation must not create an encoded file"
        );
    }

    #[test]
    fn unsupported_media_long_task_never_creates_a_successful_job() {
        let project = demo_project();
        let capabilities = MediaCapabilities::all_supported().with(
            MediaFeature::LongTasks,
            Capability::Unsupported(UnavailableReason::EngineMissing),
        );
        let mut service = MediaService::new(Box::new(MockMediaProvider::with_capabilities(
            capabilities,
            MockScenario::default(),
        )));
        let mut queue = ExportQueue::default();
        assert!(matches!(
            queue.start_simulation(
                valid_request(&project),
                &project,
                DocumentRevision::INITIAL,
                &mut service,
                MediaClock::ZERO,
            ),
            Err(ExportStartError::Submit(SubmitError::Unsupported(_)))
        ));
        assert!(queue.jobs().is_empty());
    }
}
