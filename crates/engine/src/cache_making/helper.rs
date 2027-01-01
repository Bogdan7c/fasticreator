//! Процесс-помощник: выполняет одно задание. Пока просят подождать, видеокарту не трогает.
use super::{
    frames,
    needs::masks_to_make,
    process::Word,
    task::{CacheTask, EdgesTask},
};
use crate::model::knowledge::Knowledge;
use crate::{
    cache_folder::{cache_folder, cache_home},
    cutouts::CutoutRecipe,
    ears::hear_for_motions,
    file_paces::{FileNote, FilePaces},
    format_trials::{FormatTrials, Verdict},
    helper_channel::{HelperFailure, HelperMessage, Skipped, Spoken, leave_anyway, to_line},
    mask_making::{FilmPart, clip_cut_by, refusal_in},
    model::project::Project,
    project_file, recipe_check,
    shelves::{clean_shelf, detail_shelf, edges_folder, proxy_shelf, steady_shelf},
    smooth_frames::SmoothRecipe,
    solids::Valve,
    steady_making::{ReadyPaths, needs_of, settled},
};
use media_engine::{
    Gpu, Neural, Validation, cutouts,
    denoise::{NoiseLook, make_clean},
    detail::{DetailLook, make_detailed},
    error::EngineError,
    films::{FilmFormat, FilmRecipe, FilmStyle, try_format, try_recipe},
    proxies::{file_pace, make_proxy},
    smooth::{SmoothPart, make_smooth},
    steady::{make_edges, steady_now},
    time::MediaTime,
    timeline::RetouchShelves,
    veils::{self, make_now},
};
use std::{
    cell::RefCell,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::ExitCode,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// Какую часть подготовки занимают замеры движения; остальное — накидки.
const MOTION_SHARE: f32 = 0.6;
/// То же, когда ещё и вырезают предметы; столько же занимают накидки.
const MOTION_SHARE_BESIDE_CUTOUTS: f32 = 0.1;

/// Выполняет задание из stdin, а иногда и следующие. Итог уходит последней строкой stdout.
pub fn run() -> ExitCode {
    let message = match read_task().and_then(|(task, orders)| serve(task, &orders)) {
        Ok(()) => HelperMessage::Finished,
        Err(Failure::Skipped(why)) => HelperMessage::Skipped(why),
        Err(Failure::Cancelled) => HelperMessage::Cancelled,
        Err(Failure::Broken(reason)) => HelperMessage::Failed(reason),
    };
    if let Err(error) = send(&message) {
        eprintln!("cache: некому сообщить итог {message:?}: {error}");
        return ExitCode::FAILURE;
    }
    match message {
        HelperMessage::Failed(_) => ExitCode::FAILURE,
        _ => ExitCode::SUCCESS,
    }
}

#[derive(Debug)]
pub(super) enum Failure {
    Cancelled,
    /// Ничего не сломалось, но и писать нечего.
    Skipped(Skipped),
    Broken(HelperFailure),
}

impl From<String> for Failure {
    fn from(reason: String) -> Self {
        Self::Broken(reason.into())
    }
}

impl From<EngineError> for Failure {
    fn from(error: EngineError) -> Self {
        if error == EngineError::Cancelled {
            return Self::Cancelled;
        }
        // Подробности для разбора; просившему уходит короткая причина.
        eprintln!("cache: {error}");
        Self::Broken((&error).into())
    }
}

/// Что просит тот, кто запустил помощника. Поток чтения пишет, работа читает.
#[derive(Default)]
pub(super) struct Orders {
    pub(super) is_cancelled: AtomicBool,
    is_held: Mutex<bool>,
    changed: Condvar,
    /// Физика считается своим потоком, и подождать просят и её.
    physics: Mutex<Option<Valve>>,
    /// Следующее дело для того, кто доделал своё и не ушёл. `None` — его ещё не дали или уже взяли.
    next: Mutex<Option<CacheTask>>,
    asked: Condvar,
}

impl Orders {
    fn held(&self) -> MutexGuard<'_, bool> {
        self.is_held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hold(&self, is_held: bool) {
        let mut held = self.held();
        *held = is_held;
        self.changed.notify_all();
        if let Some(physics) = &*self.physics() {
            physics.hold(is_held);
        }
    }

    fn physics(&self) -> MutexGuard<'_, Option<Valve>> {
        self.physics.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Этот расчёт тоже слушается просьб.
    pub(super) fn rule(&self, physics: Valve) {
        // Замок просьбы держат и здесь: иначе та, что пришла как раз сейчас, до расчёта не дошла бы.
        let held = self.held();
        physics.hold(*held);
        *self.physics() = Some(physics);
    }

    fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
        self.hold(false);
        // Под замком: иначе тот, кто как раз собирается уснуть, проспал бы.
        drop(self.next());
        self.asked.notify_all();
    }

    fn next(&self) -> MutexGuard<'_, Option<CacheTask>> {
        self.next.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn give(&self, task: CacheTask) {
        *self.next() = Some(task);
        self.asked.notify_all();
    }

    /// Ждёт следующего дела. `None` — больше их не будет.
    fn wait_for_task(&self) -> Option<CacheTask> {
        let is_idle = |next: &mut Option<CacheTask>| {
            next.is_none() && !self.is_cancelled.load(Ordering::Relaxed)
        };
        let next = self.asked.wait_while(self.next(), is_idle);
        next.unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Стоит, пока просят подождать.
    fn wait(&self) {
        let waiting = self.changed.wait_while(self.held(), |is_held| *is_held);
        drop(waiting.unwrap_or_else(PoisonError::into_inner));
    }
}

/// Читает задание и начинает слушать просьбы. Конец канала значит отмену.
fn read_task() -> Result<(CacheTask, Arc<Orders>), Failure> {
    let mut lines = BufReader::new(std::io::stdin()).lines();
    let Some(line) = lines.next() else {
        return Err(Failure::Cancelled);
    };
    let unreadable = |error: String| format!("The task cannot be read: {error}");
    let line = line.map_err(|error| unreadable(error.to_string()))?;
    let task = serde_json::from_str(&line).map_err(|error| unreadable(error.to_string()))?;
    let orders = Arc::new(Orders::default());
    let heard = orders.clone();
    std::thread::Builder::new()
        .name("cache-orders".into())
        .spawn(move || {
            // Сбой чтения — тоже потерянный редактор.
            for word in lines.map_while(Result::ok) {
                match Word::of(&word) {
                    Some(Word::Hold) => heard.hold(true),
                    Some(Word::Go) => heard.hold(false),
                    // Всё остальное — следующее дело.
                    None => match serde_json::from_str(&word) {
                        Ok(task) => heard.give(task),
                        Err(error) => eprintln!("cache: непонятная просьба {word}: {error}"),
                    },
                }
            }
            heard.cancel();
            leave_anyway()
        })
        .map_err(|error| format!("The helper cannot start: {error}"))?;
    Ok((task, orders))
}

/// Делает дело. Кто рисует кадры, тот не уходит, а ждёт следующего куска: падение у них общее, и кодер в процессе один.
fn serve(first: CacheTask, orders: &Arc<Orders>) -> Result<(), Failure> {
    let gpu = Gpu::headless(Validation::from_environment()).map_err(EngineError::from)?;
    let mut studio = None;
    let mut task = first;
    loop {
        let made = perform(&gpu, &task, &mut studio, orders);
        if !matches!(task, CacheTask::Frames(_)) {
            return made;
        }
        let why = match made {
            Ok(()) => None,
            Err(Failure::Skipped(why)) => Some(why),
            Err(failure) => return Err(failure),
        };
        send(&HelperMessage::Rests(why))?;
        let Some(next) = orders.wait_for_task() else {
            // Всё, о чём просили, сделано.
            return studio.map_or(Ok(()), frames::Studio::finish);
        };
        task = next;
    }
}

fn perform(
    gpu: &Gpu,
    task: &CacheTask,
    studio: &mut Option<frames::Studio>,
    orders: &Arc<Orders>,
) -> Result<(), Failure> {
    let mut spoken = Spoken::default();
    let mut report = |done: f32| {
        orders.wait();
        let Some(done) = spoken.next(f64::from(done), Instant::now()) else {
            return;
        };
        if send(&HelperMessage::Progress(done)).is_err() {
            // Просившего больше нет: работать не для кого.
            orders.cancel();
        }
    };
    match task {
        CacheTask::Edges(edges) => fill_edges(gpu, edges, orders, &mut report),
        CacheTask::Clean { part, style } => Ok(make_clean(
            gpu,
            &clean_shelf(part.look),
            part,
            &(*style).into(),
            &orders.is_cancelled,
            &mut report,
        )?),
        CacheTask::Detail { part, style } => {
            let shelf = detail_shelf(part.look);
            // Как чистили, сказано в самой просьбе.
            let clean = clean_shelf(NoiseLook::default());
            Ok(make_detailed(
                gpu,
                &neural(gpu, orders)?,
                (&shelf, &clean),
                part,
                &(*style).into(),
                &orders.is_cancelled,
                &mut report,
            )?)
        }
        CacheTask::Smooth { part, style } => draw_smooth(gpu, part, *style, orders, &mut report),
        CacheTask::Frames(task) => frames::make(gpu, task, studio, orders, &mut report),
        CacheTask::Weigh(task) => frames::weigh(gpu, task, orders, &mut report),
        CacheTask::Trial { format } => measure(gpu, *format),
        CacheTask::Check { recipe } => check(gpu, recipe),
        CacheTask::WeighFile { source, from } => {
            weigh_file(gpu, source, MediaTime::from_ticks(*from), orders)
        }
        CacheTask::Proxy { part, recipe } => {
            let shelf = proxy_shelf(part.look);
            let cancel = &orders.is_cancelled;
            make_proxy(gpu, &shelf, part, recipe, cancel, &mut report).map_err(recipe_failure)
        }
        CacheTask::Montage {
            project,
            part,
            recipe,
        } => {
            let project = project_file::decode(project.as_bytes())
                .map_err(|error| format!("The project cannot be read: {error:?}"))?;
            prepare(gpu, (project, *part), recipe, orders, &mut report)
        }
    }
}

fn fill_edges(
    gpu: &Gpu,
    task: &EdgesTask,
    orders: &Orders,
    report: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    let cancel = &orders.is_cancelled;
    let folder = edges_folder();
    Ok(make_edges(
        gpu,
        &folder,
        &task.part()?,
        task.style(),
        cancel,
        report,
    )?)
}

/// Нейросети помощника. Пока окно просит подождать, они стоят посреди кадра: тяжёлый кадр занял бы видеокарту на
/// десятки секунд, а человек уже смотрит монтаж.
fn neural(gpu: &Gpu, orders: &Arc<Orders>) -> Result<Neural, Failure> {
    let orders = orders.clone();
    let neural = Neural::start(gpu.clone(), move || orders.wait());
    Ok(neural.map_err(|error| format!("The frames cannot be drawn: {error}"))?)
}

/// Рисует плавные кадры. От выдержки имена готовых кадров не зависят: она уже в самой просьбе.
fn draw_smooth(
    gpu: &Gpu,
    part: &SmoothPart,
    style: FilmStyle,
    orders: &Arc<Orders>,
    report: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    let recipe = SmoothRecipe {
        look: part.look,
        shutter: 0.0,
    };
    let neural = neural(gpu, orders)?;
    let cancel = &orders.is_cancelled;
    let shelf = recipe.shelf();
    // Как ретушировали, сказано в самой просьбе.
    let retouched = RetouchShelves {
        clean: &clean_shelf(NoiseLook::default()),
        detail: &detail_shelf(DetailLook::default()),
    };
    Ok(make_smooth(
        gpu,
        &neural,
        (&shelf, retouched),
        part,
        &style.into(),
        cancel,
        report,
    )?)
}

/// Пробует формат и кладёт итог туда, где его ждёт окно. Просьб не слушает: проба короткая.
fn measure(gpu: &Gpu, format: FilmFormat) -> Result<(), Failure> {
    let style = FilmStyle {
        format,
        ..FilmStyle::default()
    };
    let trial = try_format(gpu, cache_home(), style)?;
    let trials = FormatTrials::of_card(&gpu.card());
    trials.remember(format, Verdict::Works(trial));
    Ok(())
}

/// Кодер выбрал владелец, и поправить дело может только он: причину он узнаёт словами FFmpeg.
fn recipe_failure(error: EngineError) -> Failure {
    match error {
        EngineError::Encode(reason) | EngineError::InvalidRequest(reason) => {
            eprintln!("cache: {reason}");
            Failure::from(reason)
        }
        error => error.into(),
    }
}

/// Пробует запись, которую описал владелец. Ответ ждёт окно.
fn check(gpu: &Gpu, recipe: &FilmRecipe) -> Result<(), Failure> {
    let trial = try_recipe(gpu, cache_home(), recipe).map_err(recipe_failure)?;
    let kept = recipe_check::remember(&cache_folder(recipe_check::FOLDER), recipe, trial);
    kept.map_err(|error| Failure::from(format!("The result cannot be saved: {error}")))
}

fn weigh_file(gpu: &Gpu, source: &Path, from: MediaTime, orders: &Orders) -> Result<(), Failure> {
    let pace = file_pace(gpu, source, from, &orders.is_cancelled)?;
    let note = pace.map_or(FileNote::NeedsNoProxy, FileNote::Takes);
    let mut paces = FilePaces::of_card(&gpu.card());
    let kept = paces.remember(source, note);
    kept.map_err(|error| Failure::from(format!("The result cannot be saved: {error}")))
}

/// Замеры движения камеры и накидки: всё, для чего экспорту пришлось бы декодировать заранее.
fn prepare(
    gpu: &Gpu,
    (project, part): (Project, FilmPart),
    recipe: &CutoutRecipe,
    orders: &Orders,
    report: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    let cancel = &orders.is_cancelled;
    // Маска едет за движением, а движение может идти под звук.
    let (project, _) = hear_for_motions(project, &Knowledge::default(), cancel)
        .map_err(|error| format!("The sound cannot be heard: {error}"))?;
    let (wanted, needs): (Vec<_>, Vec<_>) = needs_of(&project).into_iter().unzip();
    let paths = steady_now(gpu, &steady_shelf(u64::MAX), &needs, cancel, &mut |done| {
        report(MOTION_SHARE * done);
    })?;
    // Лежащее на поверхности едет за выправленным кадром, и накидка зависит от его пути.
    let ready = wanted.into_iter().zip(paths);
    let ready = ready.map(|(order, path)| (order, settled(path)));
    let ready: ReadyPaths = ready.collect();
    let is_wanted = || !cancel.load(Ordering::Relaxed);
    let needs = masks_to_make(part, &project, ready, recipe, &is_wanted)?;
    let needs = needs.ok_or(Failure::Cancelled)?;
    // Вырезать предмет дольше всего остального вместе взятого.
    let motion = if needs.cutouts.is_empty() {
        MOTION_SHARE
    } else {
        MOTION_SHARE_BESIDE_CUTOUTS
    };
    let share = if needs.cutouts.is_empty() {
        1.0 - motion
    } else {
        motion
    };
    let covered = make_now(gpu, &needs.veils, cancel, &mut |done| {
        report(motion + share * done);
    });
    covered.map_err(|veils::NotMade { need, error }| match error {
        EngineError::Cancelled => error.into(),
        error => {
            eprintln!("cache: накидка не вышла: {error}");
            let clip = needs.veils[need].clip;
            named_in(&project, &EngineError::NotCovered { clip })
        }
    })?;
    if needs.cutouts.is_empty() {
        return Ok(());
    }
    let neural = Neural::start(gpu.clone(), || {})
        .map_err(|error| format!("The object cannot be cut out: {error}"))?;
    let report = RefCell::new(report);
    let ready = motion + share;
    let report = |done: f32| (report.borrow_mut())(ready + (1.0 - ready) * done);
    let made = cutouts::make_now(gpu, &neural, &needs.cutouts, cancel, &report);
    made.map_err(|cutouts::NotMade { need, error }| match error {
        // Занятая плёнка о клипе ничего не говорит: её отпустят, и экспорт получится.
        EngineError::Cancelled | EngineError::FilmBusy(_) => error.into(),
        error => {
            eprintln!("cache: маска не вышла: {error}");
            let clip = clip_cut_by(&project, &needs.cutouts[need].cutout, recipe);
            clip.map_or_else(
                || error.into(),
                |clip| named_in(&project, &EngineError::NotCutOut { clip }),
            )
        }
    })
}

/// Отказ, который называет клип по имени.
fn named_in(project: &Project, error: &EngineError) -> Failure {
    Failure::Broken(HelperFailure::Engine(refusal_in(project, error)))
}

fn send(message: &HelperMessage) -> Result<(), String> {
    let line = to_line(message)?;
    let mut output = std::io::stdout().lock();
    output
        .write_all(line.as_bytes())
        .and_then(|()| output.flush())
        .map_err(|error| error.to_string())
}
