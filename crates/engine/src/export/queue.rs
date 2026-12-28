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
#[cfg(any(test, feature = "test-support"))]
use media_engine::export::{IfTaken, Publishing};
use media_engine::{denoise::NoiseLook, detail::DetailLook, films::FilmStyle};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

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
    /// Отменяет и ждёт не дольше `patience`: зависшего останавливают силой.
    fn cancel_within(&mut self, patience: Duration);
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

    /// Тот же заказ, каким его сделала бы кнопка в окне: в этот файл, которого при нажатии ещё не было. Проверкам есть с чем
    /// сравнить.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn ordered_from_the_window(mut self, output: &Path) -> Self {
        output.clone_into(&mut self.request.output);
        self.request.publishing = Publishing {
            if_taken: IfTaken::Refuse,
            folder: None,
        };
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

/// Одна попытка записать файл. Итог у неё один и навсегда: повтор той же задачи — уже другая попытка, и чужой судьбы он не
/// меняет.
#[derive(Clone)]
pub struct Attempt(Arc<Mutex<ExportPhase>>);

impl Attempt {
    fn begin() -> Self {
        Self(Arc::new(Mutex::new(ExportPhase::Queued)))
    }

    pub fn phase(&self) -> ExportPhase {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

pub struct ExportJob {
    id: ExportJobId,
    snapshot: ExportSnapshot,
    phase: ExportPhase,
    /// Нынешняя попытка: о ней знает и тот, кто её заказал.
    attempt: Attempt,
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

    fn enter(&mut self, phase: ExportPhase) {
        self.phase.clone_from(&phase);
        *self
            .attempt
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = phase;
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
    /// Итоги, о которых человеку ещё не сказали.
    news: Vec<ExportNews>,
    /// Сколько законченных задач помнить. Каждая держит снимок своего проекта: без него её не повторить.
    kept: usize,
    active: Option<(ExportJobId, Box<dyn ExportRun>)>,
    next_id: u64,
    /// Сколько раз исполнители подали голос.
    heard: u64,
}

impl ExportQueue {
    pub fn new(runner: Box<dyn ExportRunner>, kept: usize) -> Self {
        Self {
            runner,
            jobs: Vec::new(),
            news: Vec::new(),
            kept,
            active: None,
            next_id: 1,
            heard: 0,
        }
    }

    /// Растёт с каждым словом исполнителя. Число стоит на месте — экспорт молчит, и живой ли он, не узнать.
    pub const fn heard(&self) -> u64 {
        self.heard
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
        let begun = self.submit_watched(request, project, prepared, shelves)?;
        Ok(begun.0)
    }

    /// То же для того, кто ждёт итога: по попытке он узнает его, что бы с задачей ни делали потом.
    pub(crate) fn submit_watched(
        &mut self,
        request: ExportRequest,
        project: &Project,
        prepared: FilmStyle,
        shelves: &Shelves,
    ) -> Result<(ExportJobId, Attempt), ExportValidationError> {
        self.check(&request, project)?;
        let id = ExportJobId(self.next_id);
        self.next_id += 1;
        let attempt = Attempt::begin();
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
            attempt: attempt.clone(),
        });
        Ok((id, attempt))
    }

    /// Отменяет именно эту попытку. Она уже кончилась, а задачу запустили снова — новой это не касается.
    pub fn cancel_attempt(&mut self, attempt: &Attempt) {
        let job = self.jobs.iter().find(|job| job.attempt.is(attempt));
        if let Some(id) = job.map(ExportJob::id) {
            self.cancel(id);
        }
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
        // Прежняя попытка остаётся при своём итоге.
        job.attempt = Attempt::begin();
        job.enter(ExportPhase::Queued);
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
            (ExportPhase::Queued, _) => job.enter(ExportPhase::Cancelled),
            (ExportPhase::Running { .. }, Some((active, run))) if *active == id => {
                job.enter(ExportPhase::Cancelling);
                run.cancel();
            }
            // Остановленную задачу отменять незачем.
            _ => {}
        }
        self.forget_the_oldest();
    }

    /// Программу заканчивает система: в очереди не остаётся ничего, а идущему помощнику дают `patience`, чтобы убрал за собой.
    /// Не послушается — его остановит [`Self::advance`], который для этого зовут и дальше.
    pub fn stop_all(&mut self, patience: Duration) {
        let unfinished = self.jobs.iter().filter(|job| job.phase.is_unfinished());
        for id in unfinished.map(ExportJob::id).collect::<Vec<_>>() {
            self.cancel(id);
        }
        if let Some((_, run)) = &mut self.active {
            run.cancel_within(patience);
        }
    }

    /// Держит столько законченных, сколько велено: каждая помнит целый проект.
    fn forget_the_oldest(&mut self) {
        let finished = self.jobs.iter().filter(|job| !job.phase.is_unfinished());
        let mut extra = finished.count().saturating_sub(self.kept);
        self.jobs.retain(|job| {
            let goes = extra > 0 && !job.phase.is_unfinished();
            extra -= usize::from(goes);
            !goes
        });
        // Рассказать об итогах некому, пока окно свёрнуто: копить их без конца тоже незачем.
        let old = self.news.len().saturating_sub(self.kept);
        self.news.drain(..old);
    }

    pub fn has_work(&self) -> bool {
        self.jobs.iter().any(|job| job.phase.is_unfinished())
    }

    /// [`Self::advance`] и итоги, о которых человеку ещё не сказали.
    pub fn poll(&mut self) -> Vec<ExportNews> {
        self.advance();
        std::mem::take(&mut self.news)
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
                    job.enter(ExportPhase::Running { progress: 0.0 });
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
        self.heard += 1;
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
        job.enter(phase);
        self.news.extend(news);
        self.forget_the_oldest();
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

        fn cancel_within(&mut self, _: Duration) {}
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
        (ExportQueue::new(Box::new(runner.clone()), 100), runner)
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

    /// Отменили, а файл уже на месте: он готов, и это правда — и для окна, и для того, кто следит за попыткой.
    #[test]
    fn a_file_written_before_the_cancel_arrived_is_a_success() {
        let (mut queue, runner) = queue();
        let project = demo();
        let request = request(&project, "/tmp/a.mp4");
        let begun = queue.submit_watched(request, &project, FilmStyle::default(), &shelves());
        let (id, attempt) = begun.unwrap();
        queue.poll();
        queue.cancel(id);
        assert_eq!(attempt.phase(), ExportPhase::Cancelling);
        runner.send(RunEvent::Finished);
        let file = "a.mp4".to_owned();
        assert_eq!(queue.poll(), [ExportNews::Finished { file }]);
        assert_eq!(attempt.phase(), ExportPhase::Succeeded);
        queue.cancel(id);
        queue.cancel_attempt(&attempt);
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
    /// Законченные держат снимки проектов, поэтому их помнят не больше, чем велено. Идущего и ждущего предел не касается.
    #[test]
    fn finished_exports_do_not_keep_their_projects_forever() {
        let runner = FakeRunner::default();
        let mut queue = ExportQueue::new(Box::new(runner.clone()), 2);
        let project = demo();
        for number in 0..6 {
            let request = request(&project, &format!("/tmp/{number}.mp4"));
            let style = FilmStyle::default();
            queue.submit(request, &project, style, &shelves()).unwrap();
        }
        queue.advance();
        for _ in 0..4 {
            runner.send(RunEvent::Finished);
            queue.advance();
        }
        let left: Vec<String> = queue
            .jobs()
            .iter()
            .map(|job| file_label(job.snapshot().request()))
            .collect();
        assert_eq!(left, ["2.mp4", "3.mp4", "4.mp4", "5.mp4"]);
        // Непрочитанных итогов тоже не больше.
        assert_eq!(queue.poll().len(), 2);
    }

    /// Попытка провалилась, человек запустил задачу снова. Тот, кто заказал первую, узнаёт о провале, а не о чужом успехе, и
    /// отменить чужую не может.
    #[test]
    fn a_retry_does_not_change_the_fate_of_the_former_attempt() {
        let (mut queue, runner) = queue();
        let project = demo();
        let request = request(&project, "/tmp/a.mp4");
        let style = FilmStyle::default();
        let begun = queue.submit_watched(request, &project, style, &shelves());
        let (id, first) = begun.unwrap();
        queue.poll();
        runner.send(RunEvent::Failed("no memory".to_owned().into()));
        queue.poll();
        queue.retry(id).unwrap();
        queue.poll();
        let failed = ExportPhase::Failed("no memory".to_owned().into());
        assert_eq!(first.phase(), failed);
        queue.cancel_attempt(&first);
        assert_eq!(runner.script().cancelled, 0, "остановили чужую попытку");
        runner.send(RunEvent::Finished);
        queue.poll();
        assert_eq!(first.phase(), failed);
        assert_eq!(*queue.jobs()[0].phase(), ExportPhase::Succeeded);
    }
}
