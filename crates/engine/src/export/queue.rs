//! Очередь экспортов: снимок монтажа, состояние каждой задачи и порядок запуска.
//!
//! Одновременно работает одна задача: видеоблок у видеокарты один. Заказывают видео у ядра, и пока до заказа не дошла его очередь,
//! задача здесь только записана ([`ExportQueue::enlist`]); начать её можно после [`ExportQueue::call`].
use super::request::{ExportRequest, ExportValidationError};
use crate::cache_making::Shelved;
use crate::model::project::Project;
use crate::{
    cache_gate::{CacheGates, KeptForExport},
    cutouts::CutoutRecipe,
    shelves::Shelves,
    smooth_frames::SmoothRecipe,
    sound_graphs::SoundChoices,
};
use crate::{
    helper_channel::{HelperFailure, Unimproved},
    refusal::EngineRefusal,
};
#[cfg(any(test, feature = "test-support"))]
use media_engine::export::Publishing;
use media_engine::{
    denoise::NoiseLook,
    detail::DetailLook,
    export::{FolderMark, IfTaken},
    films::FilmStyle,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Кто умеет выполнить экспорт. Настоящий исполнитель — процесс-помощник.
pub trait ExportRunner: Send {
    /// `word_wait` — сколько, дописав файл, помощнику ждать [`ExportRun::place`].
    fn start(
        &mut self,
        snapshot: &ExportSnapshot,
        word_wait: Duration,
    ) -> Result<Box<dyn ExportRun>, String>;
}

/// Один идущий экспорт. Брошенное значение отменяет работу.
pub trait ExportRun: Send {
    /// Следующее событие, если оно уже есть; никогда не ждёт.
    fn poll(&mut self) -> Option<RunEvent>;
    /// Просит остановиться. Конец работы придёт событием.
    fn cancel(&mut self);
    /// Отменяет и ждёт не дольше `patience`: зависшего останавливают силой.
    fn cancel_within(&mut self, patience: Duration);
    /// Отвечает на [`RunEvent::ReadyToPlace`]: ставь файл на место.
    fn place(&mut self);
}

#[derive(Debug, Clone, PartialEq)]
pub enum RunEvent {
    /// Доля готового от 0 до 1.
    Progress(f32),
    /// Эти клипы пойдут в файл без улучшения, о котором просили.
    Unimproved(Vec<Unimproved>),
    /// Помощник пополнил общую полку.
    Shelved(Box<Shelved>),
    /// Ролик дописан и ждёт слова, чтобы встать на место.
    ReadyToPlace,
    /// Готовое встало поверх лежавшего там файла.
    Replaced,
    Finished,
    Cancelled,
    Failed(HelperFailure),
}

impl RunEvent {
    /// Кончилась ли на этом работа исполнителя.
    pub(super) const fn is_last(&self) -> bool {
        match self {
            Self::Progress(_)
            | Self::Unimproved(_)
            | Self::Shelved(_)
            | Self::ReadyToPlace
            | Self::Replaced => false,
            Self::Finished | Self::Cancelled | Self::Failed(_) => true,
        }
    }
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
    /// `prepared` — чем писать недостающие кадры, `shelves` — чем и как улучшать всё остальное.
    pub(crate) fn new(
        request: ExportRequest,
        project: Project,
        prepared: FilmStyle,
        shelves: &Shelves,
    ) -> Self {
        Self {
            project,
            request,
            prepared,
            recipe: shelves.recipe.as_ref().clone(),
            smooth: SmoothRecipe::of(&shelves.smooth),
            sound: *shelves.sounds.choices(),
            noise: shelves.clean.look(),
            detail: shelves.detail.look(),
            kept_physics: shelves.physics.beside_project.clone(),
        }
    }

    /// Можно ли начинать такой экспорт прямо сейчас. Ходит на диск, поэтому зовут без замка очереди.
    pub(crate) fn check(&self) -> Result<(), ExportValidationError> {
        self.request.check(&self.project)
    }

    /// Одно место на диске, без исходников: остальное с мига заказа не меняется.
    pub(crate) fn check_place(&self) -> Result<(), ExportValidationError> {
        self.request.check_place()
    }

    /// Пути исходников этого монтажа, как они в нём записаны. Диска не читает.
    pub(crate) fn source_paths(&self) -> Vec<String> {
        let sources = self.project.media_sources().iter();
        let paths = sources.filter_map(|source| source.asset_path().map(str::to_owned));
        paths.collect()
    }

    /// Тот же заказ ещё раз: меняется только папка, в которую теперь разрешили писать, и файл, который согласились заменить. `None` — нового согласия нет, а прежнее осталось о прежнем файле.
    pub(crate) fn again_in(&self, folder: FolderMark, consent: Option<IfTaken>) -> Self {
        let mut again = self.clone();
        let publishing = &mut again.request.publishing;
        publishing.folder = Some(folder);
        publishing.if_taken = consent.unwrap_or(publishing.if_taken);
        again
    }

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

    pub const fn prepared(&self) -> FilmStyle {
        self.prepared
    }

    pub const fn recipe(&self) -> &CutoutRecipe {
        &self.recipe
    }

    pub fn kept_physics(&self) -> Option<&Path> {
        self.kept_physics.as_deref()
    }

    pub(crate) const fn smooth(&self) -> SmoothRecipe {
        self.smooth
    }

    /// Как считать графы звука.
    pub(crate) const fn sound(&self) -> SoundChoices {
        self.sound
    }

    pub const fn noise(&self) -> NoiseLook {
        self.noise
    }

    pub(crate) const fn detail(&self) -> DetailLook {
        self.detail
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ExportJobId(u64);

impl ExportJobId {
    /// Номер строки в списке видео: под ним о ней говорят чужие программы.
    pub(crate) const fn number(self) -> u64 {
        self.0
    }

    /// Номер для проверки, которой очередь ни к чему.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn of_tests(number: u64) -> Self {
        Self(number)
    }

    /// Строка с таким номером. Есть ли она, скажет сама очередь.
    pub(crate) const fn numbered(number: u64) -> Self {
        Self(number)
    }
}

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
    pub const fn is_unfinished(&self) -> bool {
        matches!(self, Self::Queued | Self::Running { .. } | Self::Cancelling)
    }
}

/// Одна попытка записать файл. Итог у неё один и навсегда: повтор той же задачи — уже другая попытка, и чужой судьбы он не
/// меняет.
#[derive(Clone)]
pub struct Attempt(Arc<Mutex<Course>>);

/// Как она идёт.
struct Course {
    phase: ExportPhase,
    /// Клипы, которые пойдут в файл без улучшения.
    unimproved: Vec<Unimproved>,
    late_cancel: LateCancel,
    /// Просил ли остановить человек или программа. Сторож и остановка самой очереди сюда не пишут: у них свои слова.
    is_cancel_asked: bool,
    /// Помощник сказал, что поставил файл поверх лежавшего там.
    is_replaced: bool,
    /// Готовое в кеше, которое пойдёт в этот файл. Занято с мига, когда заказ приняли, и до конца попытки, чем бы она ни кончилась.
    kept: Option<Arc<KeptForExport>>,
}

impl Attempt {
    fn begin(gates: &CacheGates) -> Self {
        Self(Arc::new(Mutex::new(Course {
            phase: ExportPhase::Queued,
            unimproved: Vec::new(),
            late_cancel: LateCancel::NotAsked,
            is_cancel_asked: false,
            is_replaced: false,
            kept: Some(Arc::new(gates.keep_for_export())),
        })))
    }

    /// Ждёт, пока с нужных полок уйдёт очистка, начатая до заказа. Зовут перед самым запуском и без замка очереди. Ложь — ждать велели перестать.
    pub(crate) fn settle(&self, should_stop: &dyn Fn() -> bool) -> bool {
        // Замок попытки на время ожидания отпускают: о ней спрашивают и под кадром.
        let kept = self.course().kept.clone();
        kept.is_none_or(|kept| kept.settle(should_stop))
    }

    fn course(&self) -> MutexGuard<'_, Course> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn phase(&self) -> ExportPhase {
        self.course().phase.clone()
    }

    /// Какие клипы вышли в этот файл без улучшения, о котором просили.
    pub fn unimproved(&self) -> Vec<Unimproved> {
        self.course().unimproved.clone()
    }

    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

pub struct ExportJob {
    id: ExportJobId,
    snapshot: Arc<ExportSnapshot>,
    phase: ExportPhase,
    /// Нынешняя попытка: о ней знает и тот, кто её заказал.
    attempt: Attempt,
    turn: Turn,
    /// Почему видео остановили сами: помощник молчал слишком долго, или заменять файл стало нельзя. Уйдёт он как остановленный, но для человека это неудача.
    given_up: Option<HelperFailure>,
    /// Видел ли человек, чем кончилось.
    is_seen: bool,
    last_word: LastWord,
}

/// Кто говорит помощнику «ставь файл на место».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LastWord {
    /// Сама очередь, как только помощник спросит: сверять нечего.
    Queue,
    /// Тот, кто несёт работу ядра: прежде он сверит право. `is_asked` — помощник уже спросил, `waits` — сколько он ждёт ответа.
    Carrier { is_asked: bool, waits: Duration },
}

/// Дошла ли до задачи очередь ядра.
enum Turn {
    /// Ещё нет, и начинать рано. Пропадёт заказ — строка станет такой, какой была до него.
    Awaited(Option<Former>),
    Called,
}

/// Чем была строка до повтора.
struct Former {
    snapshot: Arc<ExportSnapshot>,
    phase: ExportPhase,
    attempt: Attempt,
}

impl ExportJob {
    pub const fn id(&self) -> ExportJobId {
        self.id
    }

    pub fn snapshot(&self) -> &ExportSnapshot {
        &self.snapshot
    }

    /// Можно ли повторить: неудачу и отменённое. Готовое повторять незачем, а незаконченное ещё идёт.
    const fn can_repeat(&self) -> bool {
        matches!(self.phase, ExportPhase::Failed(_) | ExportPhase::Cancelled)
    }

    const fn is_ready(&self) -> bool {
        matches!(
            (&self.phase, &self.turn),
            (ExportPhase::Queued, Turn::Called)
        )
    }

    pub const fn phase(&self) -> &ExportPhase {
        &self.phase
    }

    /// Какие клипы вышли в файл без улучшения, о котором просили.
    pub fn unimproved(&self) -> Vec<Unimproved> {
        self.attempt.unimproved()
    }

    /// Не отменяли ли видео, которое всё же вышло.
    pub fn late_cancel(&self) -> LateCancel {
        self.attempt.course().late_cancel
    }

    fn enter(&mut self, phase: ExportPhase) {
        self.phase.clone_from(&phase);
        let mut course = self.attempt.course();
        if !phase.is_unfinished() {
            course.kept = None;
        }
        course.phase = phase;
    }
}

/// Чем закончилась задача: приложение говорит об этом пользователю.
#[derive(Debug, Clone, PartialEq)]
pub enum ExportNews {
    Finished {
        file: String,
        /// Клипы, которым не досталось улучшения, о котором просили.
        unimproved: Vec<Unimproved>,
        late_cancel: LateCancel,
    },
    Failed {
        file: String,
        reason: HelperFailure,
    },
    /// Строку, которую никто не видел, пришлось забыть: их набралось слишком много. Повторить её уже нельзя.
    Forgotten,
}

/// Что стало с отменой видео, которое всё же вышло.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LateCancel {
    /// Отмены не было.
    NotAsked,
    /// Отмена опоздала: файл уже записан.
    Written,
    /// Опоздала, а готовое встало поверх лежавшего там файла: прежнего больше нет.
    Replaced,
}

impl LateCancel {
    const fn of(is_replaced: bool) -> Self {
        if is_replaced {
            Self::Replaced
        } else {
            Self::Written
        }
    }
}

/// Почему повтор не записали.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotEnlisted {
    /// Этот файл уже пишет другая задача.
    SameFile,
    /// Повторять нечего: строки нет, она готова или ещё идёт.
    Gone,
}

/// Столько итогов ждут, пока о них расскажут. Рассказывать некому, пока окно свёрнуто, а у службы без окна — никогда, и без конца их не копят. Не настройка: серию такой длины человек не
/// заказывает, а место это занимает один раз, около мегабайта.
const NEWS_AT_MOST: usize = 10_000;
/// Больше законченных строк не держат, даже если их никто не видел, — разве что человек сам велел помнить больше. Не настройка: это предел памяти, каждая помнит целый проект.
const FINISHED_AT_MOST: usize = 1_000;

pub struct ExportQueue {
    runner: Box<dyn ExportRunner>,
    gates: CacheGates,
    jobs: Vec<ExportJob>,
    /// Итоги, о которых человеку ещё не сказали.
    news: Vec<(ExportJobId, ExportNews)>,
    /// Чем помощники пополнили общую полку и о чём ещё не рассказали тем, кто по ней рисует.
    shelved: Vec<Shelved>,
    /// Сколько законченных задач помнить. Каждая держит снимок своего проекта: без него её не повторить.
    kept: usize,
    active: Option<(ExportJobId, Box<dyn ExportRun>)>,
    next_id: u64,
    /// Сколько раз исполнители подали голос.
    heard: u64,
    /// Смотреть на список некому.
    is_unwatched: bool,
}

impl ExportQueue {
    /// `gates` — полки кеша: принятое видео занимает на них то, что ему понадобится.
    pub fn new(runner: Box<dyn ExportRunner>, kept: usize, gates: CacheGates) -> Self {
        Self {
            runner,
            gates,
            jobs: Vec::new(),
            news: Vec::new(),
            shelved: Vec::new(),
            kept,
            active: None,
            next_id: 1,
            heard: 0,
            is_unwatched: false,
        }
    }

    /// Растёт с каждым словом исполнителя. Число стоит на месте — экспорт молчит, и живой ли он, не узнать.
    pub const fn heard(&self) -> u64 {
        self.heard
    }

    pub fn jobs(&self) -> &[ExportJob] {
        &self.jobs
    }

    /// Записывает заказанное: всё или ничего. Начинать рано — позовёт [`Self::call`]. Место на диске проверили раньше и без замка, а
    /// здесь только то, не пишет ли этот файл кто-то ещё. Ошибка — какие по счёту видео делят свой файл с другим: все сразу, чтобы человек исправил их за раз.
    pub(crate) fn enlist(
        &mut self,
        snapshots: Vec<Arc<ExportSnapshot>>,
    ) -> Result<Vec<(ExportJobId, Attempt)>, Vec<usize>> {
        let outputs = snapshots.iter().map(|own| own.request.output.as_path());
        let sharing = self.sharing(outputs);
        if !sharing.is_empty() {
            return Err(sharing);
        }
        let enlisted = snapshots.into_iter().map(|snapshot| {
            let id = ExportJobId(self.next_id);
            self.next_id += 1;
            let attempt = Attempt::begin(&self.gates);
            self.jobs.push(ExportJob {
                id,
                snapshot,
                phase: ExportPhase::Queued,
                attempt: attempt.clone(),
                turn: Turn::Awaited(None),
                given_up: None,
                is_seen: false,
                last_word: LastWord::Queue,
            });
            (id, attempt)
        });
        Ok(enlisted.collect())
    }

    /// Какие по счёту из этих файлов уже кто-то пишет: другая задача или соседнее видео того же заказа.
    pub(crate) fn sharing<'a>(
        &self,
        outputs: impl Iterator<Item = &'a Path> + Clone,
    ) -> Vec<usize> {
        let mut writers: HashMap<&Path, usize> = HashMap::new();
        for output in outputs.clone() {
            *writers.entry(output).or_default() += 1;
        }
        let shares = |output: &Path| self.is_written(output) || writers[output] > 1;
        let sharing = outputs.enumerate().filter(|(_, output)| shares(output));
        sharing.map(|(place, _)| place).collect()
    }

    /// Снимок, который можно вывести ещё раз. `None` — такой строки уже нет, или она готова, или ещё не кончилась.
    pub(crate) fn repeatable(&self, id: ExportJobId) -> Option<Arc<ExportSnapshot>> {
        let job = self.jobs.iter().find(|job| job.id == id)?;
        job.can_repeat().then(|| Arc::clone(&job.snapshot))
    }

    /// То же, что [`Self::enlist`], для повтора: строка остаётся на своём месте, а попытка у неё новая. Прежняя остаётся при своём итоге.
    pub(crate) fn enlist_again(
        &mut self,
        id: ExportJobId,
        snapshot: Arc<ExportSnapshot>,
    ) -> Result<Attempt, NotEnlisted> {
        if self.is_written(&snapshot.request.output) {
            return Err(NotEnlisted::SameFile);
        }
        let job = self.jobs.iter_mut().find(|job| job.id == id);
        let job = job.filter(|job| job.can_repeat());
        let job = job.ok_or(NotEnlisted::Gone)?;
        let attempt = Attempt::begin(&self.gates);
        job.turn = Turn::Awaited(Some(Former {
            snapshot: std::mem::replace(&mut job.snapshot, snapshot),
            phase: std::mem::replace(&mut job.phase, ExportPhase::Queued),
            attempt: std::mem::replace(&mut job.attempt, attempt.clone()),
        }));
        (job.given_up, job.is_seen) = (None, false);
        job.last_word = LastWord::Queue;
        Ok(attempt)
    }

    /// До заказа дошла очередь ядра: ближайший [`Self::advance`] его начнёт. Ложь — человек успел отменить его и сам.
    pub(crate) fn call(&mut self, attempt: &Attempt) -> bool {
        let Some(job) = self.job_of(attempt) else {
            return false;
        };
        job.turn = Turn::Called;
        job.phase == ExportPhase::Queued
    }

    /// Слово о переезде файла этой попытки скажет тот, кто зовёт: перед этим он сверит право. `waits` — сколько помощнику ждать,
    /// пока тот ответит.
    pub(crate) fn guard(&mut self, attempt: &Attempt, waits: Duration) {
        if let Some(job) = self.job_of(attempt) {
            job.last_word = LastWord::Carrier {
                is_asked: false,
                waits,
            };
        }
    }

    /// Ждёт ли помощник этой попытки слова от того, кто её [охраняет](Self::guard).
    pub(crate) fn awaits_word(&mut self, attempt: &Attempt) -> bool {
        let job = self.job_of(attempt);
        job.is_some_and(|job| matches!(job.last_word, LastWord::Carrier { is_asked: true, .. }))
    }

    /// Право на месте: файл ставят. Отменённому за это время слова уже не говорят.
    pub(crate) fn give_word(&mut self, attempt: &Attempt) {
        let Some(job) = self.job_of(attempt) else {
            return;
        };
        if let LastWord::Carrier { is_asked, .. } = &mut job.last_word {
            *is_asked = false;
        }
        let (id, is_going) = (job.id, job.phase != ExportPhase::Cancelling);
        let run = self.active.as_mut().filter(|(active, _)| *active == id);
        if let Some((_, run)) = run.filter(|_| is_going) {
            run.place();
        }
    }

    /// Принятый заказ отменили раньше, чем до него дошла очередь. Начатого это не касается.
    pub(crate) fn cancel_waiting(&mut self, attempt: &Attempt) {
        let job = self.job_of(attempt);
        let job = job.filter(|job| matches!(job.turn, Turn::Awaited(_)));
        if let Some(job) = job.filter(|job| job.phase == ExportPhase::Queued) {
            job.enter(ExportPhase::Cancelled);
            self.forget_the_oldest();
        }
    }

    /// Заказа больше нет: ядро его не приняло. Начатого и отменённого это не касается.
    pub(crate) fn withdraw(&mut self, attempt: &Attempt) {
        let Some(place) = self.jobs.iter().position(|job| job.attempt.is(attempt)) else {
            return;
        };
        let job = &mut self.jobs[place];
        if job.phase != ExportPhase::Queued {
            return;
        }
        match std::mem::replace(&mut job.turn, Turn::Called) {
            Turn::Called => {}
            Turn::Awaited(None) => {
                self.jobs.remove(place);
            }
            Turn::Awaited(Some(former)) => {
                job.snapshot = former.snapshot;
                job.phase = former.phase;
                job.attempt = former.attempt;
            }
        }
    }

    /// Начать не вышло: пока заказ ждал, его место на диске пропало.
    pub(crate) fn fail(&mut self, attempt: &Attempt, reason: HelperFailure) {
        if let Some(id) = self.job_of(attempt).map(|job| job.id) {
            self.follow(id, RunEvent::Failed(reason));
        }
    }

    /// Помощник слишком долго молчит. Дальше его не ждут: он уходит сам, а зависшего останавливает [`Self::advance`].
    pub(crate) fn give_up(&mut self, attempt: &Attempt) {
        // Либо его так и не завели: кодер не вернул тот, у кого он был.
        self.abandon(attempt, HelperFailure::Engine(EngineRefusal::HelperSilent));
    }

    /// Тот, кто двигал очередь, упал посреди дела этой попытки. Идущего помощника останавливают обычной дорогой и ждут его
    /// выхода; если очередь уже выпустила его из рук или ещё не заводила, строка кончается сразу.
    pub(crate) fn abandon_after_a_crash(&mut self, attempt: &Attempt, why: HelperFailure) {
        let Some(job) = self.job_of(attempt) else {
            return;
        };
        let (id, is_unfinished) = (job.id, job.phase.is_unfinished());
        if matches!(&self.active, Some((active, _)) if *active == id) {
            self.abandon(attempt, why);
        } else if is_unfinished {
            self.follow(id, RunEvent::Failed(why));
        }
    }

    /// Упало снова на той же попытке: выхода помощника больше не ждут. Канал к нему закрывается вместе с исполнителем, и
    /// уходит он сам.
    pub(crate) fn forsake(&mut self, attempt: &Attempt, why: HelperFailure) {
        let Some(job) = self.job_of(attempt) else {
            return;
        };
        let (id, is_unfinished) = (job.id, job.phase.is_unfinished());
        self.active.take_if(|(active, _)| *active == id);
        if is_unfinished {
            self.follow(id, RunEvent::Failed(why));
        }
    }

    /// Дописывать нельзя или незачем. Человеку это неудача, и причина — `why`.
    pub(crate) fn abandon(&mut self, attempt: &Attempt, why: HelperFailure) {
        let Some(job) = self.job_of(attempt) else {
            return;
        };
        if job.phase == ExportPhase::Queued {
            return self.fail(attempt, why);
        }
        // Уже отменённый человеком уходит как отменённый, сколько бы ни молчал.
        if !matches!(job.phase, ExportPhase::Running { .. }) {
            return;
        }
        job.given_up = Some(why);
        let id = job.id;
        self.halt(id);
    }

    fn job_of(&mut self, attempt: &Attempt) -> Option<&mut ExportJob> {
        self.jobs.iter_mut().find(|job| job.attempt.is(attempt))
    }

    /// Пишет ли этот файл или вот-вот начнёт писать другая задача.
    fn is_written(&self, output: &Path) -> bool {
        let mut unfinished = self.jobs.iter().filter(|job| job.phase.is_unfinished());
        unfinished.any(|job| job.snapshot.request.output == output)
    }

    /// Отменяет именно эту попытку. Она уже кончилась, а задачу запустили снова — новой это не касается.
    pub fn cancel_attempt(&mut self, attempt: &Attempt) {
        let job = self.jobs.iter().find(|job| job.attempt.is(attempt));
        if let Some(id) = job.map(ExportJob::id) {
            self.cancel(id);
        }
    }

    /// Просьба человека или программы остановить видео. Опоздала — об этом говорят: кнопку нажимали у идущего.
    pub fn cancel(&mut self, id: ExportJobId) {
        let Some(job) = self.job_mut(id) else {
            return self.came_too_late(id);
        };
        job.attempt.course().is_cancel_asked = true;
        if job.phase == ExportPhase::Succeeded {
            return self.came_too_late(id);
        }
        self.halt(id);
    }

    /// Видео дописалось раньше, чем дошла просьба об отмене. Итог, который ещё не забрали, поправляют; забранный говорят заново.
    fn came_too_late(&mut self, id: ExportJobId) {
        let job = self.jobs.iter().find(|job| job.id == id);
        // Строку без списка перед глазами могли уже забыть: тогда остаётся только непрочитанный итог.
        let job = job.filter(|job| job.phase == ExportPhase::Succeeded);
        let late = match job.map(|job| job.attempt.course()) {
            Some(mut course) => {
                if course.late_cancel != LateCancel::NotAsked {
                    return;
                }
                course.late_cancel = LateCancel::of(course.is_replaced);
                Some(course.late_cancel)
            }
            None => None,
        };
        let untold = self.news.iter_mut().filter(|(own, _)| *own == id);
        for (_, news) in untold {
            if let ExportNews::Finished { late_cancel, .. } = news {
                if *late_cancel == LateCancel::NotAsked {
                    *late_cancel = late.unwrap_or(LateCancel::Written);
                }
                return;
            }
        }
        let (Some(job), Some(late_cancel)) = (job, late) else {
            return;
        };
        let news = ExportNews::Finished {
            file: file_label(&job.snapshot.request),
            unimproved: job.unimproved(),
            late_cancel,
        };
        self.news.push((id, news));
    }

    /// Останавливает незаконченное, кто бы ни велел.
    fn halt(&mut self, id: ExportJobId) {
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
            self.halt(id);
        }
        if let Some((_, run)) = &mut self.active {
            run.cancel_within(patience);
        }
    }

    /// Держит столько законченных, сколько велено: каждая помнит целый проект. Предел действует на увиденное. Сорвавшееся и отменённое, которых человек ещё не видел, остаются: о них
    /// узнают отсюда, и повторяют их отсюда же. Готовое место уступает сразу: повторять в нём нечего.
    fn forget_the_oldest(&mut self) {
        let is_unseen = |job: &ExportJob| {
            let is_lost = matches!(job.phase, ExportPhase::Failed(_) | ExportPhase::Cancelled);
            is_lost && !job.is_seen && !self.is_unwatched
        };
        let finished = self.jobs.iter().filter(|job| !job.phase.is_unfinished());
        let (unseen, seen): (Vec<_>, Vec<_>) = finished.partition(|job| is_unseen(job));
        // Предел общий, и первым уступает увиденное. Человек велел помнить больше — больше и помнят.
        let limit = FINISHED_AT_MOST.max(self.kept);
        let kept = self.kept.min(limit.saturating_sub(unseen.len()));
        let ids = |jobs: &[&ExportJob], extra: usize| -> Vec<ExportJobId> {
            jobs.iter().take(extra).map(|job| job.id).collect()
        };
        let old = ids(&seen, seen.len().saturating_sub(kept));
        let lost = ids(&unseen, unseen.len().saturating_sub(limit));
        let goes = |id| old.contains(&id) || lost.contains(&id);
        self.jobs.retain(|job| !goes(job.id));
        let told = lost.into_iter().map(|id| (id, ExportNews::Forgotten));
        self.news.extend(told);
        let old = self.news.len().saturating_sub(NEWS_AT_MOST);
        self.news.drain(..old);
    }

    pub fn has_work(&self) -> bool {
        self.jobs.iter().any(|job| job.phase.is_unfinished())
    }

    /// Итоги, о которых человеку ещё не сказали.
    pub fn take_news(&mut self) -> Vec<(ExportJobId, ExportNews)> {
        std::mem::take(&mut self.news)
    }

    /// Чем пополнили общую полку с прошлого раза.
    pub(super) fn take_shelved(&mut self) -> Vec<Shelved> {
        std::mem::take(&mut self.shelved)
    }

    /// Человек видел, чем кончилось это видео: дальше строка уступает место новым, как и остальные.
    pub fn saw(&mut self, id: ExportJobId) {
        if let Some(job) = self.job_mut(id).filter(|job| !job.is_seen) {
            job.is_seen = true;
            self.forget_the_oldest();
        }
    }

    /// Списка перед глазами ни у кого нет: владелец читает терминал. Ждать, пока строки увидят, незачем.
    pub(crate) fn is_never_watched(&mut self) {
        self.is_unwatched = true;
    }

    /// Забирает события идущего экспорта и запускает следующий. Двигать очередь могут несколько хозяев: итоги дождутся того,
    /// кто о них рассказывает. Снаружи её двигает стол: [`ExportDesk::advance`](super::ExportDesk::advance).
    pub(super) fn advance(&mut self) {
        while let Some((id, run)) = &mut self.active {
            let Some(event) = run.poll() else {
                return;
            };
            let id = *id;
            if event == RunEvent::ReadyToPlace {
                self.heard += 1;
                let job = self.jobs.iter_mut().find(|job| job.id == id);
                match job.map(|job| &mut job.last_word) {
                    Some(LastWord::Carrier { is_asked, .. }) => *is_asked = true,
                    _ => run.place(),
                }
                continue;
            }
            if event.is_last() {
                self.active = None;
            }
            self.follow(id, event);
        }
        while self.active.is_none() {
            let mut queued = self.jobs.iter_mut();
            let Some(job) = queued.find(|job| job.is_ready()) else {
                break;
            };
            // Сама очередь отвечает в том же шаге, что и услышала вопрос: ждать ей отвечающего незачем.
            let word_wait = match job.last_word {
                LastWord::Carrier { waits, .. } => waits,
                LastWord::Queue => Duration::MAX,
            };
            match self.runner.start(&job.snapshot, word_wait) {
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
        let event = match event {
            RunEvent::Cancelled => {
                let why = job.given_up.take();
                why.map_or(RunEvent::Cancelled, RunEvent::Failed)
            }
            event => event,
        };
        let (phase, news) = match event {
            // После просьбы остановиться полоса не должна ползти дальше.
            RunEvent::Progress(_) if job.phase == ExportPhase::Cancelling => return,
            RunEvent::Progress(progress) => (ExportPhase::Running { progress }, None),
            // Файл мог дописаться раньше, чем дошла отмена: тогда он готов, и это правда.
            RunEvent::Unimproved(clips) => {
                job.attempt.course().unimproved = clips;
                return;
            }
            // И отменённое видео полку уже пополнило.
            RunEvent::Shelved(own) => {
                self.shelved.push(*own);
                return;
            }
            RunEvent::Replaced => {
                job.attempt.course().is_replaced = true;
                return;
            }
            // Отвечает на это [`Self::advance`]: строке тут меняться не в чем.
            RunEvent::ReadyToPlace => return,
            RunEvent::Finished => {
                let unimproved = job.unimproved();
                // Отменили, а помощник уже поставил файл на место: он готов, и человеку это говорят прямо. Что стало с лежавшим
                // там файлом, знает помощник, а не данное ему разрешение.
                let late_cancel = {
                    let mut course = job.attempt.course();
                    let is_late = job.phase == ExportPhase::Cancelling && course.is_cancel_asked;
                    if is_late {
                        course.late_cancel = LateCancel::of(course.is_replaced);
                    }
                    course.late_cancel
                };
                let news = ExportNews::Finished {
                    file,
                    unimproved,
                    late_cancel,
                };
                (ExportPhase::Succeeded, Some(news))
            }
            RunEvent::Cancelled => (ExportPhase::Cancelled, None),
            RunEvent::Failed(reason) => (
                ExportPhase::Failed(reason.clone()),
                Some(ExportNews::Failed { file, reason }),
            ),
        };
        job.enter(phase);
        self.news.extend(news.map(|news| (id, news)));
        self.forget_the_oldest();
    }

    fn job_mut(&mut self, id: ExportJobId) -> Option<&mut ExportJob> {
        self.jobs.iter_mut().find(|job| job.id == id)
    }
}

/// Заказ, до которого очередь ядра уже дошла: проверкам самой очереди ядро ни к чему.
#[cfg(any(test, feature = "test-support"))]
impl ExportQueue {
    /// Очередь, рядом с которой никто не чистит кеш.
    pub fn alone(runner: Box<dyn ExportRunner>, kept: usize) -> Self {
        Self::new(runner, kept, CacheGates::default())
    }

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

    pub(crate) fn submit_watched(
        &mut self,
        request: ExportRequest,
        project: &Project,
        prepared: FilmStyle,
        shelves: &Shelves,
    ) -> Result<(ExportJobId, Attempt), ExportValidationError> {
        let snapshot = ExportSnapshot::new(request, project.clone(), prepared, shelves);
        snapshot.check()?;
        let enlisted = self.enlist(vec![Arc::new(snapshot)]);
        let enlisted = enlisted.map_err(|_| ExportValidationError::AlreadyExporting)?;
        let begun = enlisted.into_iter().next();
        let begun = begun.ok_or(ExportValidationError::MissingFileName)?;
        self.call(&begun.1);
        Ok(begun)
    }

    /// [`Self::advance`] и итоги, о которых человеку ещё не сказали.
    pub fn poll(&mut self) -> Vec<ExportNews> {
        self.advance();
        let news = self.take_news().into_iter();
        news.map(|(_, news)| news).collect()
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
    use super::{super::protocol::ExportTask, *};
    use crate::helper_channel::to_line;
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
        /// Сколько раз исполнителю велели поставить файл.
        pub placed: usize,
        /// Сколько каждому запущенному ждать этого слова.
        pub word_waits: Vec<Duration>,
        /// Столько раз подряд уронить того, кто заводит помощника или спрашивает его о новостях.
        pub start_panics: usize,
        pub poll_panics: usize,
        pub(crate) refusal: Option<String>,
    }

    #[derive(Clone, Default)]
    pub struct FakeRunner(Arc<Mutex<Script>>);

    impl FakeRunner {
        pub fn script(&self) -> MutexGuard<'_, Script> {
            self.0.lock().unwrap()
        }

        /// Всё ли сказанное уже услышали.
        pub fn is_heard(&self) -> bool {
            self.script().events.is_empty()
        }

        pub fn send(&self, event: RunEvent) {
            self.script().events.push_back(event);
        }
    }

    /// Задание, с которым редактор запускает помощника, — для проверок, где помощника запускают сами.
    pub fn told_to_helper(
        snapshot: &ExportSnapshot,
        word_wait: Duration,
    ) -> Result<String, String> {
        to_line(&ExportTask::new(snapshot, word_wait)?)
    }

    /// Роняет поток, если проверка велела. Сценарий к этому мигу уже отпущен: он нужен ей и дальше.
    fn fall_if_told(left: impl Fn(&mut Script) -> &mut usize, runner: &FakeRunner) {
        let is_told = {
            let mut script = runner.script();
            let left = left(&mut script);
            let is_told = *left > 0;
            *left = left.saturating_sub(1);
            is_told
        };
        assert!(!is_told, "поток экспорта роняют нарочно");
    }

    impl ExportRunner for FakeRunner {
        fn start(
            &mut self,
            snapshot: &ExportSnapshot,
            word_wait: Duration,
        ) -> Result<Box<dyn ExportRun>, String> {
            fall_if_told(|script| &mut script.start_panics, self);
            if let Some(reason) = self.script().refusal.take() {
                return Err(reason);
            }
            self.script().started.push(snapshot.clone());
            self.script().word_waits.push(word_wait);
            Ok(Box::new(self.clone()))
        }
    }

    impl ExportRun for FakeRunner {
        fn poll(&mut self) -> Option<RunEvent> {
            fall_if_told(|script| &mut script.poll_panics, self);
            self.script().events.pop_front()
        }

        fn cancel(&mut self) {
            self.script().cancelled += 1;
        }

        fn cancel_within(&mut self, _: Duration) {}

        fn place(&mut self) {
            self.script().placed += 1;
        }
    }
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
