//! Очередь экспортов: снимок монтажа, состояние каждой задачи и порядок запуска.
//!
//! Одновременно работает одна задача: видеоблок у видеокарты один.
use super::request::{ExportRequest, ExportValidationError};
use crate::helper_channel::HelperFailure;
use crate::model::project::Project;
use crate::{
    cutouts::CutoutRecipe, shelves::Shelves, smooth_frames::SmoothRecipe,
    sound_graphs::SoundChoices,
};
use media_engine::{denoise::NoiseLook, detail::DetailLook, films::FilmStyle};
use std::path::{Path, PathBuf};

/// Кто умеет выполнить экспорт. Настоящий исполнитель — процесс-помощник.
pub trait ExportRunner: Send {
    fn start(&mut self, snapshot: &ExportSnapshot) -> Result<Box<dyn ExportRun>, String>;
}

/// Один идущий экспорт. Брошенное значение отменяет работу.
pub trait ExportRun: Send {
    /// Следующее событие, если оно уже есть; никогда не ждёт.
    fn poll(&mut self) -> Option<RunEvent>;
    /// Просит остановиться. Конец работы придёт событием.
    fn cancel(&mut self);
}

#[derive(Debug, Clone, PartialEq)]
pub enum RunEvent {
    /// Доля готового от 0 до 1.
    Progress(f32),
    Finished,
    Cancelled,
    Failed(HelperFailure),
}

/// Монтаж на момент нажатия Export: поздние правки в файл не попадут.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportSnapshot {
    project: Project,
    request: ExportRequest,
    /// Чем писать кадры, которых монтажу не хватает впрок.
    prepared: FilmStyle,
    /// Чем вырезать предметы.
    recipe: CutoutRecipe,
    /// Как рисовать плавные кадры.
    smooth: SmoothRecipe,
    sound: SoundChoices,
    /// Как чистить шум.
    noise: NoiseLook,
    /// Как прибавлять детали.
    detail: DetailLook,
    /// Где лежит физика, закреплённая за проектом.
    kept_physics: Option<PathBuf>,
}

impl ExportSnapshot {
    pub const fn request(&self) -> &ExportRequest {
        &self.request
    }

    pub const fn project(&self) -> &Project {
        &self.project
    }

    /// Тот же заказ, но в другой файл: проверкам есть с чем сравнить.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn written_to(mut self, output: &Path) -> Self {
        output.clone_into(&mut self.request.output);
        self
    }

    pub(crate) const fn prepared(&self) -> FilmStyle {
        self.prepared
    }

    pub const fn recipe(&self) -> &CutoutRecipe {
        &self.recipe
    }

    pub(crate) fn kept_physics(&self) -> Option<&Path> {
        self.kept_physics.as_deref()
    }

    pub(crate) const fn smooth(&self) -> SmoothRecipe {
        self.smooth
    }

    /// Как считать графы звука.
    pub(crate) const fn sound(&self) -> SoundChoices {
        self.sound
    }

    pub(crate) const fn noise(&self) -> NoiseLook {
        self.noise
    }

    pub(crate) const fn detail(&self) -> DetailLook {
        self.detail
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportJobId(u64);

#[derive(Debug, Clone, PartialEq)]
pub enum ExportPhase {
    Queued,
    Running { progress: f32 },
    Cancelling,
    Succeeded,
    Failed(HelperFailure),
    Cancelled,
}

impl ExportPhase {
    const fn is_unfinished(&self) -> bool {
        matches!(self, Self::Queued | Self::Running { .. } | Self::Cancelling)
    }
}

pub struct ExportJob {
    id: ExportJobId,
    snapshot: ExportSnapshot,
    phase: ExportPhase,
    /// Итог, о котором человеку ещё не сказали.
    news: Option<ExportNews>,
}

impl ExportJob {
    pub const fn id(&self) -> ExportJobId {
        self.id
    }

    pub const fn snapshot(&self) -> &ExportSnapshot {
        &self.snapshot
    }

    pub const fn phase(&self) -> &ExportPhase {
        &self.phase
    }
}

/// Чем закончилась задача: приложение говорит об этом пользователю.
#[derive(Debug, Clone, PartialEq)]
pub enum ExportNews {
    Finished { file: String },
    Failed { file: String, reason: HelperFailure },
}

pub struct ExportQueue {
    runner: Box<dyn ExportRunner>,
    jobs: Vec<ExportJob>,
    active: Option<(ExportJobId, Box<dyn ExportRun>)>,
    next_id: u64,
}

impl ExportQueue {
    pub fn new(runner: Box<dyn ExportRunner>) -> Self {
        Self {
            runner,
            jobs: Vec::new(),
            active: None,
            next_id: 1,
        }
    }

    pub fn jobs(&self) -> &[ExportJob] {
        &self.jobs
    }

    /// Можно ли начинать такой экспорт прямо сейчас.
    pub fn check(
        &self,
        request: &ExportRequest,
        project: &Project,
    ) -> Result<(), ExportValidationError> {
        request.validate(project)?;
        request.check_destination(project)?;
        self.check_free(request)
    }

    /// Ставит экспорт в очередь. Запустит его ближайший [`Self::poll`].
    pub fn submit(
        &mut self,
        request: ExportRequest,
        project: &Project,
        prepared: FilmStyle,
        shelves: &Shelves,
    ) -> Result<ExportJobId, ExportValidationError> {
        self.check(&request, project)?;
        let id = ExportJobId(self.next_id);
        self.next_id += 1;
        self.jobs.push(ExportJob {
            id,
            snapshot: ExportSnapshot {
                project: project.clone(),
                request,
                prepared,
                recipe: shelves.recipe.as_ref().clone(),
                smooth: SmoothRecipe::of(&shelves.smooth),
                sound: *shelves.sounds.choices(),
                noise: shelves.clean.look(),
                detail: shelves.detail.look(),
                kept_physics: shelves.physics.beside_project.clone(),
            },
            phase: ExportPhase::Queued,
            news: None,
        });
        Ok(id)
    }

    /// Повторяет неудачный или отменённый экспорт с тем же снимком монтажа.
    pub fn retry(&mut self, id: ExportJobId) -> Result<(), ExportValidationError> {
        let Some(place) = self.jobs.iter().position(|job| job.id == id) else {
            return Ok(());
        };
        let job = &self.jobs[place];
        if !matches!(job.phase, ExportPhase::Failed(_) | ExportPhase::Cancelled) {
            return Ok(());
        }
        // За это время папка могла исчезнуть, а файл — достаться другой задаче.
        let (project, request) = (&job.snapshot.project, &job.snapshot.request);
        request.check_destination(project)?;
        self.check_free(request)?;
        let job = &mut self.jobs[place];
        job.phase = ExportPhase::Queued;
        job.news = None;
        Ok(())
    }

    fn check_free(&self, request: &ExportRequest) -> Result<(), ExportValidationError> {
        let is_taken = self
            .jobs
            .iter()
            .any(|job| job.phase.is_unfinished() && job.snapshot.request.output == request.output);
        if is_taken {
            return Err(ExportValidationError::AlreadyExporting);
        }
        Ok(())
    }

    pub fn cancel(&mut self, id: ExportJobId) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return;
        };
        match (&job.phase, &mut self.active) {
            (ExportPhase::Queued, _) => job.phase = ExportPhase::Cancelled,
            (ExportPhase::Running { .. }, Some((active, run))) if *active == id => {
                job.phase = ExportPhase::Cancelling;
                run.cancel();
            }
            // Остановленную задачу отменять незачем.
            _ => {}
        }
    }

    pub fn has_work(&self) -> bool {
        self.jobs.iter().any(|job| job.phase.is_unfinished())
    }

    /// [`Self::advance`] и итоги, о которых человеку ещё не сказали.
    pub fn poll(&mut self) -> Vec<ExportNews> {
        self.advance();
        let jobs = self.jobs.iter_mut();
        jobs.filter_map(|job| job.news.take()).collect()
    }

    /// Чем кончилась или как идёт эта задача. `None` — её уже забыли.
    pub fn phase(&self, id: ExportJobId) -> Option<&ExportPhase> {
        let job = self.jobs.iter().find(|job| job.id == id);
        job.map(ExportJob::phase)
    }

    /// Забывает законченную задачу: в списке её никто не увидит.
    pub fn forget(&mut self, id: ExportJobId) {
        self.jobs
            .retain(|job| job.id != id || job.phase.is_unfinished());
    }

    /// Забирает события идущего экспорта и запускает следующий. Двигать очередь могут несколько хозяев: итоги дождутся того,
    /// кто о них рассказывает.
    pub fn advance(&mut self) {
        while let Some((id, run)) = &mut self.active {
            let Some(event) = run.poll() else {
                return;
            };
            let id = *id;
            if !matches!(event, RunEvent::Progress(_)) {
                self.active = None;
            }
            self.follow(id, event);
        }
        while self.active.is_none() {
            let mut queued = self.jobs.iter_mut();
            let Some(job) = queued.find(|job| job.phase == ExportPhase::Queued) else {
                break;
            };
            match self.runner.start(&job.snapshot) {
                Ok(run) => {
                    job.phase = ExportPhase::Running { progress: 0.0 };
                    self.active = Some((job.id, run));
                }
                Err(reason) => {
                    let id = job.id;
                    self.follow(id, RunEvent::Failed(reason.into()));
                }
            }
        }
    }

    fn follow(&mut self, id: ExportJobId, event: RunEvent) {
        let Some(job) = self.job_mut(id) else {
            return;
        };
        let file = file_label(&job.snapshot.request);
        let (phase, news) = match event {
            // После просьбы остановиться полоса не должна ползти дальше.
            RunEvent::Progress(_) if job.phase == ExportPhase::Cancelling => return,
            RunEvent::Progress(progress) => (ExportPhase::Running { progress }, None),
            // Файл мог дописаться раньше, чем дошла отмена: тогда он готов, и это правда.
            RunEvent::Finished => (ExportPhase::Succeeded, Some(ExportNews::Finished { file })),
            RunEvent::Cancelled => (ExportPhase::Cancelled, None),
            RunEvent::Failed(reason) => (
                ExportPhase::Failed(reason.clone()),
                Some(ExportNews::Failed { file, reason }),
            ),
        };
        job.phase = phase;
        job.news = news;
    }

    fn job_mut(&mut self, id: ExportJobId) -> Option<&mut ExportJob> {
        self.jobs.iter_mut().find(|job| job.id == id)
    }
}

fn file_label(request: &ExportRequest) -> String {
    let name = request.output.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Исполнитель, которым управляет тест.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex, MutexGuard},
    };

    #[derive(Default)]
    pub struct Script {
        /// Снимки в порядке запуска.
        pub started: Vec<ExportSnapshot>,
        pub(crate) events: VecDeque<RunEvent>,
        pub cancelled: usize,
        pub(crate) refusal: Option<String>,
    }

    #[derive(Clone, Default)]
    pub struct FakeRunner(Arc<Mutex<Script>>);

    impl FakeRunner {
        pub fn script(&self) -> MutexGuard<'_, Script> {
            self.0.lock().unwrap()
        }

        pub fn send(&self, event: RunEvent) {
            self.script().events.push_back(event);
        }
    }

    impl ExportRunner for FakeRunner {
        fn start(&mut self, snapshot: &ExportSnapshot) -> Result<Box<dyn ExportRun>, String> {
            if let Some(reason) = self.script().refusal.take() {
                return Err(reason);
            }
            self.script().started.push(snapshot.clone());
            Ok(Box::new(self.clone()))
        }
    }

    impl ExportRun for FakeRunner {
        fn poll(&mut self) -> Option<RunEvent> {
            self.script().events.pop_front()
        }

        fn cancel(&mut self) {
            self.script().cancelled += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::request::tests::{demo, request};
    use super::{fake::FakeRunner, *};
    use crate::test_support::DirectEdits;

    fn shelves() -> Shelves {
        Shelves::within(std::env::temp_dir())
    }

    fn queue() -> (ExportQueue, FakeRunner) {
        let runner = FakeRunner::default();
        (ExportQueue::new(Box::new(runner.clone())), runner)
    }

    #[test]
    fn exports_run_one_by_one_with_the_montage_of_their_own_moment() {
        let (mut queue, runner) = queue();
        let first = demo();
        let mut second = first.clone();
        second.add_marker(crate::model::time::Time::ZERO).unwrap();
        queue
            .submit(
                request(&first, "/tmp/a.mp4"),
                &first,
                FilmStyle::default(),
                &shelves(),
            )
            .unwrap();
        queue
            .submit(
                request(&first, "/tmp/b.mp4"),
                &second,
                FilmStyle::default(),
                &shelves(),
            )
            .unwrap();
        assert_eq!(queue.poll(), []);
        assert_eq!(runner.script().started.len(), 1, "второй ждёт первого");
        runner.send(RunEvent::Progress(0.5));
        assert_eq!(queue.poll(), []);
        assert_eq!(
            *queue.jobs()[0].phase(),
            ExportPhase::Running { progress: 0.5 }
        );
        runner.send(RunEvent::Finished);
        let file = "a.mp4".to_owned();
        assert_eq!(queue.poll(), [ExportNews::Finished { file }]);
        let started = &runner.script().started;
        assert_eq!(
            [started[0].project(), started[1].project()],
            [&first, &second]
        );
        assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Succeeded);
    }

    #[test]
    fn cancel_waits_for_the_runner_and_ignores_late_progress() {
        let (mut queue, runner) = queue();
        let project = demo();
        let id = queue
            .submit(
                request(&project, "/tmp/a.mp4"),
                &project,
                FilmStyle::default(),
                &shelves(),
            )
            .unwrap();
        let waiting = queue
            .submit(
                request(&project, "/tmp/b.mp4"),
                &project,
                FilmStyle::default(),
                &shelves(),
            )
            .unwrap();
        queue.poll();
        queue.cancel(waiting);
        assert_eq!(*queue.jobs()[1].phase(), ExportPhase::Cancelled);
        assert_eq!(
            runner.script().cancelled,
            0,
            "ждущая задача чужую не трогает"
        );
        queue.cancel(id);
        queue.cancel(id);
        assert_eq!(runner.script().cancelled, 1);
        runner.send(RunEvent::Progress(0.9));
        queue.poll();
        assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Cancelling);
        runner.send(RunEvent::Cancelled);
        queue.poll();
        assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Cancelled);
        assert!(!queue.has_work());
        queue.retry(id).unwrap();
        queue.poll();
        assert_eq!(runner.script().started.len(), 2);
    }

    #[test]
    fn two_unfinished_exports_never_share_a_file() {
        let (mut queue, _runner) = queue();
        let project = demo();
        let mut submit = || {
            queue.submit(
                request(&project, "/tmp/a.mp4"),
                &project,
                FilmStyle::default(),
                &shelves(),
            )
        };
        let first = submit().unwrap();
        assert_eq!(submit(), Err(ExportValidationError::AlreadyExporting));
        queue.cancel(first);
        queue
            .submit(
                request(&project, "/tmp/a.mp4"),
                &project,
                FilmStyle::default(),
                &shelves(),
            )
            .unwrap();
        let refused = queue.retry(first);
        assert_eq!(refused, Err(ExportValidationError::AlreadyExporting));
        assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Cancelled);
    }

    #[test]
    fn refused_start_is_a_failure_and_the_next_job_still_runs() {
        let (mut queue, runner) = queue();
        let project = demo();
        runner.script().refusal = Some("no memory".into());
        for name in ["/tmp/a.mp4", "/tmp/b.mp4"] {
            queue
                .submit(
                    request(&project, name),
                    &project,
                    FilmStyle::default(),
                    &shelves(),
                )
                .unwrap();
        }
        let (file, reason) = ("a.mp4".to_owned(), "no memory".to_owned().into());
        assert_eq!(queue.poll(), [ExportNews::Failed { file, reason }]);
        assert_eq!(
            *queue.jobs()[1].phase(),
            ExportPhase::Running { progress: 0.0 }
        );
    }
}
