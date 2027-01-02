//! Процесс-помощник: читает задание, собирает тот же монтаж, что показывает превью, и пишет файл.
use super::protocol::{ExportTask, PLACE_WORD};
use super::request::{ExportCodec, ExportContainer};
use super::shortfall::{unimproved, with_contents_seen_now};
use crate::black_box::{Errand, Settings};
use crate::broken_physics::{Halt, PhysicsGuard, PhysicsWatch};
use crate::cache_making::{self, CacheTask, Control, lacks_masks, make};
use crate::effect_permits::EffectPermits;
use crate::effect_trial::{HelperJudge, permits_now};
use crate::helper_channel::{HelperFailure, HelperMessage, Spoken, leave_anyway, to_line};
use crate::helpers::Alone;
use crate::mask_making::{FilmPart, absent_error, refusal_in};
use crate::model::ids::MediaId;
use crate::model::knowledge::Knowledge;
use crate::model::project::Project;
use crate::model::time::{Time, TimeRange};
use crate::project_file::unresolved_sources;
use crate::refusal::EngineRefusal;
use crate::{
    automation::{SoundAutomation, listen_to},
    ears::hear_for_motions,
    plan::{PlaybackPlan, WorldMaker},
    shelves::{Shelves, steady_shelf},
    solids::{SolidsWorks, Stock},
    sound_graphs::SoundGraphs,
    steady_making::{ReadyPaths, shelved_paths},
    timeline::build_timeline,
    whole_montage::{Side, sources_within},
};
use media_engine::{
    Gpu, Neural, Validation,
    cleaning::clean_now,
    copies::{CopyLook, CopyNeed, CopyPart, CopyShelf},
    error::EngineError,
    export::{
        Container, DraftFile, ExportCoder, ExportErrand, ExportSettings, ExportWatch, SoundTrack,
        VideoCodec, export_for,
    },
    reshape::SpareSpace,
    smooth::{SmoothNeed, SmoothShelf},
    time::{FrameRate, MediaRange, MediaTime},
    timeline::{PixelSize, Timeline},
};
use std::{
    cell::RefCell,
    collections::HashSet,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::{Duration, Instant},
};

/// Выполняет одно задание из stdin. Итог уходит последней строкой stdout. `black_box` — что помнить о работе:
/// при провале это уходит в вывод ошибок.
pub fn run(black_box: &Settings) -> ExitCode {
    let errand = Errand::start(black_box);
    let done = read_task()
        .and_then(|(task, control, word)| perform(&task, (&control, word), &ExportCoder::open));
    let message = match done {
        Ok(()) => HelperMessage::Finished,
        Err(Stop::Cancelled) => HelperMessage::Cancelled,
        Err(Stop::Failed(reason)) => HelperMessage::Failed(reason),
    };
    if matches!(message, HelperMessage::Failed(_))
        && let Err(error) = errand.tell(&mut std::io::stderr().lock())
    {
        eprintln!("export: журнал помощника не записан: {error}");
    }
    if let Err(error) = send(&message) {
        eprintln!("export: некому сообщить итог {message:?}: {error}");
        return ExitCode::FAILURE;
    }
    match message {
        HelperMessage::Failed(_) => ExitCode::FAILURE,
        _ => ExitCode::SUCCESS,
    }
}

#[derive(Debug)]
enum Stop {
    Cancelled,
    Failed(HelperFailure),
}

impl From<String> for Stop {
    fn from(reason: String) -> Self {
        Self::Failed(reason.into())
    }
}

impl From<cache_making::Stop> for Stop {
    fn from(stop: cache_making::Stop) -> Self {
        match stop {
            cache_making::Stop::Cancelled => Self::Cancelled,
            cache_making::Stop::Failed(reason) => Self::Failed(reason),
            // Так отвечают только о готовых кадрах, а их экспорт не просит.
            cache_making::Stop::Skipped(_) => "The helper had nothing to do".to_owned().into(),
            cache_making::Stop::NotStarted(why) => format!("Cannot start: {why}").into(),
        }
    }
}

impl From<EngineError> for Stop {
    fn from(error: EngineError) -> Self {
        // Подробности для разбора; пользователю уходит короткая причина.
        eprintln!("export: {error}");
        match error {
            EngineError::Cancelled => Self::Cancelled,
            EngineError::Encode(reason) => format!("The video encoder failed: {reason}").into(),
            EngineError::Output { reason, .. } => {
                format!("The file cannot be written: {reason}").into()
            }
            EngineError::InvalidRequest(_) => {
                "This montage cannot be exported with these settings."
                    .to_owned()
                    .into()
            }
            other => Self::Failed(HelperFailure::from(&other)),
        }
    }
}

/// Читает задание и начинает следить за каналом: его конец значит отмену, а [`PLACE_WORD`] — разрешение поставить файл на место.
fn read_task() -> Result<(ExportTask, Arc<Control>, Receiver<()>), Stop> {
    let mut input = BufReader::new(std::io::stdin());
    let mut line = String::new();
    let read = input
        .read_line(&mut line)
        .map_err(|error| format!("The export task cannot be read: {error}"))?;
    if read == 0 {
        return Err(Stop::Cancelled);
    }
    let task = serde_json::from_str(&line)
        .map_err(|error| format!("The export task cannot be read: {error}"))?;
    let control = Arc::new(Control::default());
    let heard = control.clone();
    let (say, word) = channel();
    std::thread::Builder::new()
        .name("export-cancel".into())
        .spawn(move || {
            // Сбой чтения — тоже потерянный редактор.
            for line in input.lines().map_while(Result::ok) {
                if line == PLACE_WORD && say.send(()).is_err() {
                    break;
                }
            }
            heard.cancel.store(true, Ordering::Relaxed);
            // Ждущий слова должен узнать, что его не будет, раньше, чем процесс уйдёт сам.
            drop(say);
            leave_anyway()
        })
        .map_err(|error| format!("The exporter cannot start: {error}"))?;
    Ok((task, control, word))
}

/// Чем пишут: проверкам кодер видеокарты недоступен.
type OpenCoder<'a> = &'a dyn Fn(&ExportErrand, &ExportSettings) -> Result<ExportCoder, EngineError>;

/// Слово редактора о переезде готового файла: откуда оно придёт и сколько его ждать.
struct EditorWord {
    heard: Receiver<()>,
    wait: Duration,
}

/// `word` — сюда приходит слово редактора о переезде готового файла.
fn perform(
    task: &ExportTask,
    (control, word): (&Control, Receiver<()>),
    open_coder: OpenCoder<'_>,
) -> Result<(), Stop> {
    let cancel = &control.cancel;
    let settings = settings(task);
    // Раньше всего долгого и раньше видеокарты: занятое место или пропавшая папка не ждут ни кодера, ни копий.
    let errand = ExportErrand::default();
    ExportCoder::check_destination(&errand, &settings)?;
    let project = with_contents_seen_now(task.montage()?);
    // Движения под звук нужны уже первому снимку монтажа: по нему видно, что показать.
    let (project, knowledge) = hear_for_motions(project, &Knowledge::default(), cancel)?;
    let range = TimeRange::new(
        Time::from_ticks(task.start_ticks),
        Time::from_ticks(task.end_ticks),
    )
    .map_err(|error| format!("The export range is wrong: {error:?}"))?;
    let plan = PlaybackPlan::snapshot(&project)
        .map_err(|error| format!("The project cannot be read: {error:?}"))?;
    let offline: HashSet<MediaId> = unresolved_sources(&project).into_iter().collect();
    let lost = lost_sources(&project, &plan, range, &offline);
    if !lost.is_empty() {
        return Err(Stop::Failed(HelperFailure::MissingFiles(lost)));
    }
    let mut telling = Spoken::default();
    let mut report = |done: f64| {
        let Some(done) = telling.next(done, Instant::now()) else {
            return;
        };
        if send(&HelperMessage::Progress(done)).is_err() {
            // Редактора больше нет: дописывать файл не для кого.
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let mut prepared = 0.0;
    let (steadied, spent) = prepare(task, &project, control, &mut report)?;
    prepared += spent;
    let knowledge = knowledge.with_steady_pictures(steadied.pictures(&project));
    let hearing = listen_to(&plan, cancel)?;
    let automation = SoundAutomation::of(&plan, &hearing);
    let gpu = Gpu::headless(Validation::from_environment()).map_err(EngineError::from)?;
    let backstage = Backstage::new(
        &gpu,
        task,
        (&project, &knowledge),
        steadied,
        &offline,
        &automation,
        cancel,
    );
    let shelves = &backstage.shelves;
    let mut timeline = backstage.without_falls()?;
    // Кадры отсчитываются так, как пойдут в файл: у него бывает своя частота.
    timeline.frame_rate = settings.frame_rate;
    // Каждый шаг берёт готовое у прошлого: шум, детали, плавные кадры.
    let before = prepared;
    let needs = timeline.footage_to_clean(settings.range);
    let style = task.prepared;
    prepared += make_copies(
        (&shelves.clean, &needs),
        |part| CacheTask::Clean { part, style },
        control,
        CLEAN_SHARE,
        &mut |done| report(before + done),
    )?;
    let before = prepared;
    let needs = timeline.footage_to_detail(settings.range);
    prepared += make_copies(
        (&shelves.detail, &needs),
        |part| CacheTask::Detail { part, style },
        control,
        DETAIL_SHARE,
        &mut |done| report(before + done),
    )?;
    let before = prepared;
    prepared += draw_smooth(task, &timeline, &settings, shelves, control, &mut |done| {
        report(before + done);
    })?;
    // Всё, что могли, уже сделано. Чего не вышло, того в файле не будет, и узнать об этом надо не от зрителей.
    let left = unimproved(&project, (&timeline, settings.range), range, shelves);
    if !left.is_empty() && send(&HelperMessage::Unimproved(left)).is_err() {
        cancel.store(true, Ordering::Relaxed);
    }
    if matches!(settings.sound, SoundTrack::Aac { .. }) {
        let before = prepared;
        clean_voices(&gpu, &timeline, cancel, &mut |done| {
            prepared = before + CLEANING_SHARE;
            report(before + CLEANING_SHARE * f64::from(done));
        })?;
    }
    let cleaned = prepared;
    // Готовое сделали другие процессы, и в этом ещё не открывали ни одного видео. Теперь — кодер, и только за ним монтаж с физикой: см. `Backstage::with_falls`.
    let coder = open_coder(&errand, &settings)?;
    let go_on = || !cancel.load(Ordering::Relaxed);
    let (timeline, physics) = {
        // Длинный файл с физикой читают не один миг, и молчать об этом нельзя.
        let voice = RefCell::new(&mut report);
        backstage.trusted(&coder, &settings, &|| {
            (voice.borrow_mut())(cleaned);
            go_on()
        })?
    };
    if !go_on() {
        return Err(Stop::Cancelled);
    }
    // Последним: всё, что готовилось выше, меряло сам монтаж.
    let spare = if task.crops {
        SpareSpace::Crop
    } else {
        SpareSpace::Bars
    };
    let timeline = timeline.in_shape_of(settings.size, spare);
    let mut report = |done| report(cleaned + (1.0 - cleaned) * done);
    let word = EditorWord {
        heard: word,
        wait: task.word_wait,
    };
    write_down(&project, &physics, (cancel, &word), &mut report, |watch| {
        export_for(errand, coder, &gpu, &timeline, &settings, cancel, watch)
    })
}

/// Пишет файл и бросает его, как только сорвётся физика, на которой он стоит: ролик, где предметы повисли в воздухе, хуже ошибки. `project` — монтаж, который пишут: клип, из-за
/// которого не вышло, человеку называют по имени.
fn write_down(
    project: &Project,
    physics: &PhysicsWatch,
    (cancel, word): (&AtomicBool, &EditorWord),
    report: &mut dyn FnMut(f64),
    export: impl FnOnce(&mut dyn ExportWatch) -> Result<(), EngineError>,
) -> Result<(), Stop> {
    let mut telling = Telling {
        progress: report,
        cancel,
        physics: PhysicsGuard::new(physics, cancel),
        word,
        is_unanswered: false,
    };
    // Инструменты, которые отвечают на удары, дождались расчёта, ещё когда собирали монтаж: бывает, что рисовать уже и незачем.
    let written = if telling.physics.may_go_on() {
        export(&mut telling)
    } else {
        Err(EngineError::Cancelled)
    };
    // Сорвалась физика — о ней и говорят, даже если не готова и маска: без физики и готовая маска стояла бы не там.
    if let Some(halt) = telling.physics.halted() {
        let refusal = match halt {
            Halt::Broke => EngineRefusal::Physics,
            Halt::Recounted => EngineRefusal::PhysicsLost,
        };
        return Err(Stop::Failed(refusal.into()));
    }
    // Редактор жив, но так и не ответил: это не отмена, и человеку говорят, почему ролика нет.
    if telling.is_unanswered {
        return Err(Stop::Failed(EngineRefusal::EditorSilent.into()));
    }
    written.map_err(|error| match error {
        // Номер клипа человеку ничего не говорит.
        EngineError::NotCutOut { .. }
        | EngineError::NotCovered { .. }
        | EngineError::NotSteadied { .. } => {
            eprintln!("export: {error}");
            Stop::Failed(refusal_in(project, &error).into())
        }
        error => error.into(),
    })
}

/// Рассказывает редактору, как идёт запись.
struct Telling<'a> {
    progress: &'a mut dyn FnMut(f64),
    cancel: &'a AtomicBool,
    physics: PhysicsGuard<'a>,
    /// Сюда приходит слово редактора о переезде.
    word: &'a EditorWord,
    /// Слова не дождались за отведённое время.
    is_unanswered: bool,
}

impl ExportWatch for Telling<'_> {
    fn begun(&mut self, draft: &DraftFile) {
        if send(&HelperMessage::Draft(draft.clone())).is_err() {
            // Редактора больше нет, и убирать за нами некому: дальше не пишем.
            self.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn progress(&mut self, done: f64) {
        // На место файл встаёт только без отмены, так что и последний кадр не опоздает.
        if self.physics.may_go_on() {
            (self.progress)(done);
        }
    }

    fn replaced(&mut self) {
        if let Err(error) = send(&HelperMessage::Replaced) {
            eprintln!("export: редактору не сказать, что прежний файл заменён: {error}");
        }
    }

    /// Право на файл сверяет редактор: помощник о правах не знает. Закрытый канал — слова не будет.
    fn may_place(&mut self) -> bool {
        if send(&HelperMessage::ReadyToPlace).is_err() {
            return false;
        }
        let answer = self.word.heard.recv_timeout(self.word.wait);
        self.is_unanswered = matches!(answer, Err(RecvTimeoutError::Timeout));
        answer.is_ok()
    }
}

/// Из чего собирают монтаж экспорта. Делают это не раз: сперва — чтобы узнать, что улучшить, потом — чтобы записать.
struct Backstage<'a> {
    gpu: &'a Gpu,
    project: &'a Project,
    knowledge: &'a Knowledge,
    offline: &'a HashSet<MediaId>,
    automation: &'a SoundAutomation,
    /// Откуда монтаж берёт готовое.
    shelves: Shelves,
    permits: EffectPermits,
}

impl<'a> Backstage<'a> {
    /// Титры и маски едут за выправленным кадром, поэтому снимок проекта берут заново: пути камеры `steadied` в нём уже показаны.
    fn new(
        gpu: &'a Gpu,
        task: &ExportTask,
        (project, knowledge): (&'a Project, &'a Knowledge),
        steadied: ReadyPaths,
        offline: &'a HashSet<MediaId>,
        automation: &'a SoundAutomation,
        cancel: &AtomicBool,
    ) -> Self {
        let shelves = Shelves {
            steadied,
            sounds: SoundGraphs::of_helper(gpu.clone(), task.sound),
            ..task.shelves()
        };
        Self {
            gpu,
            project,
            knowledge,
            offline,
            automation,
            shelves,
            // Редактор обычно уже всё проверил, и итоги просто читаются с диска.
            permits: permits_now(&HelperJudge::new(gpu), project, &Alone::until(cancel)),
        }
    }

    /// Монтаж, где падающие предметы стоят. Его не записывают: по нему только узнают, какие файлы улучшить.
    fn without_falls(&self) -> Result<Timeline, Stop> {
        self.timeline(&self.shelves, None)
    }

    /// Монтаж для записи. `_coder` — доказательство, что кодер уже открыт: силуэты предметов снимают с тех же видео и файлы при этом закрывают, а после закрытого декодера открытый кодер подвесил
    /// бы видеоблок.
    fn with_falls(&self, shelves: &Shelves, _coder: &ExportCoder) -> Result<Timeline, Stop> {
        let solids = SolidsWorks::new(self.gpu.clone(), Arc::new(|| {})).map_err(|error| {
            eprintln!("export: физика не завелась: {error}");
            Stop::Failed(EngineRefusal::Physics.into())
        })?;
        let stock = Stock {
            offline: self.offline.clone(),
            shelves: shelves.clone(),
            permits: self.permits.clone(),
            purpose: crate::plan::Purpose::Final,
        };
        self.timeline(shelves, Some(solids.maker(stock)))
    }

    fn timeline(
        &self,
        shelves: &Shelves,
        falls: Option<Arc<dyn WorldMaker>>,
    ) -> Result<Timeline, Stop> {
        let plan = PlaybackPlan::snapshot_with(self.project, self.knowledge, falls)
            .map_err(|error| format!("The project cannot be read: {error:?}"))?;
        Ok(build_timeline(
            &plan,
            self.offline,
            self.automation,
            shelves,
            &self.permits,
        ))
    }

    /// Монтаж, который ляжет в файл, и физика под ним. Файлы с готовыми падениями к этому мигу прочитаны до конца: подвёл хоть один — монтаж собирают снова, потому что удары, на которые отвечают
    /// звук и пыль, в нём уже стоят по прежнему падению. `go_on` спрашивают, пока читают.
    fn trusted(
        &self,
        coder: &ExportCoder,
        settings: &ExportSettings,
        go_on: &dyn Fn() -> bool,
    ) -> Result<(Timeline, PhysicsWatch), Stop> {
        let mut let_downs = 0;
        loop {
            let shelves = self.shelves.after_let_downs(let_downs);
            let mut timeline = self.with_falls(&shelves, coder)?;
            timeline.frame_rate = settings.frame_rate;
            let physics = match settings.sound {
                SoundTrack::None => PhysicsWatch::of_picture(&timeline, &settings.frames()),
                SoundTrack::Aac { .. } => {
                    PhysicsWatch::of_film(&timeline, &settings.frames(), settings.range)
                }
            };
            // Всё, что можно было, уже сделано: расчёт, которому и теперь чего-то не хватает, в ролике был бы не тем.
            if let Some(absent) = physics.absent().first() {
                let refusal = refusal_in(self.project, &absent_error(*absent));
                return Err(Stop::Failed(refusal.into()));
            }
            if physics.has_whole_sources(go_on) {
                return Ok((timeline, physics));
            }
            let_downs += 1;
        }
    }
}

/// Доля полосы, которая достаётся очистке голоса, если её ещё не сделал редактор.
const CLEANING_SHARE: f64 = 0.2;
/// То же для замеров движения и накидок.
const MONTAGE_SHARE: f64 = 0.2;
/// И для краёв кадра.
const EDGES_SHARE: f64 = 0.2;
/// И для чистки шума.
const CLEAN_SHARE: f64 = 0.1;
/// И для деталей: они дольше всего.
const DETAIL_SHARE: f64 = 0.3;
/// И для плавных кадров: каждый рисуется дольше, чем пишется.
const SMOOTH_SHARE: f64 = 0.3;

/// Всё, для чего пришлось бы декодировать до записи: замеры движения, накидки и края. Считают это
/// другие процессы: в том, где закрывали декодер, кодер подвешивает видеоблок. Отдаёт готовые пути
/// камеры и долю полосы, которую заняла работа.
fn prepare(
    task: &ExportTask,
    project: &Project,
    control: &Control,
    report: &mut dyn FnMut(f64),
) -> Result<(ReadyPaths, f64), Stop> {
    // За пределом следит окно редактора: помощник про него не знает.
    let shelf = steady_shelf(u64::MAX);
    let known = || shelved_paths(project, &shelf);
    let mut spent = 0.0;
    let (ready, _) = known();
    let ExportSettings {
        range, frame_rate, ..
    } = settings(task);
    let part = FilmPart::new(range, frame_rate);
    let montage = CacheTask::Montage {
        project: task.project.clone(),
        part,
        recipe: task.recipe.clone(),
    };
    let lacks = |ready| {
        let is_wanted = || !control.cancel.load(Ordering::Relaxed);
        let lacks = lacks_masks(part, project, ready, &task.recipe, &is_wanted)?;
        lacks.ok_or(Stop::Cancelled)
    };
    let is_unsteady = ready.waiting().next().is_some();
    if is_unsteady || lacks(ready)? {
        fill(&montage, control, &mut |done| {
            report(MONTAGE_SHARE * f64::from(done));
        })?;
        spent = MONTAGE_SHARE;
    }
    let (ready, lacking) = known();
    if lacking.is_empty() {
        return Ok((ready, spent));
    }
    let count = lacking.len() as f64;
    for (number, part) in lacking.iter().enumerate() {
        let edges = CacheTask::edges(part, task.prepared);
        let outcome = fill(&edges, control, &mut |done| {
            report(spent + EDGES_SHARE * (number as f64 + f64::from(done)) / count);
        });
        match outcome {
            // Без краёв картинка просто приближена сильнее: так же она выглядит и в окне.
            Err(cache_making::Stop::Failed(reason)) => {
                eprintln!(
                    "export: края {} не достроены: {reason:?}",
                    part.source.display()
                );
            }
            outcome => outcome?,
        }
    }
    let (ready, _) = known();
    // С краями путь камеры стал другим, а накидка лежит в выправленном кадре.
    if lacks(ready.clone())? {
        fill(&montage, control, &mut |_| {})?;
    }
    Ok((ready, spent + EDGES_SHARE))
}

/// Пополняет общую полку и говорит об этом редактору: рисует он по ней же, и без этих слов показывал бы кадр не таким, каким он уйдёт в файл.
fn fill(
    task: &CacheTask,
    control: &Control,
    report: &mut dyn FnMut(f32),
) -> Result<(), cache_making::Stop> {
    make(task, control, report)?;
    let told = task
        .fills()
        .map(|own| send(&HelperMessage::Shelved(Box::new(own))));
    if told.is_some_and(|told| told.is_err()) {
        // Редактора больше нет: дописывать файл не для кого.
        control.cancel.store(true, Ordering::Relaxed);
    }
    Ok(())
}

/// Делает копии файлов, до которых редактор не дошёл: без шума или с деталями. `share` — какая доля полосы на это
/// отведена. Отдаёт долю, которую работа заняла.
fn make_copies<L: CopyLook>(
    (shelf, needs): (&CopyShelf<L>, &[CopyNeed<L>]),
    order: impl Fn(CopyPart<L>) -> CacheTask,
    control: &Control,
    share: f64,
    report: &mut dyn FnMut(f64),
) -> Result<f64, Stop> {
    let mut parts: Vec<&CopyPart<L>> = needs.iter().flat_map(|need| &need.parts).collect();
    // Один файл бывает в монтаже много раз.
    let mut known = HashSet::new();
    parts.retain(|part| known.insert(*part) && !shelf.has(part));
    let count = parts.len() as f64;
    let mut hopeless: HashSet<&Path> = HashSet::new();
    for (done, part) in parts.iter().enumerate() {
        if hopeless.contains(part.source.as_path()) {
            continue;
        }
        let outcome = fill(&order((*part).clone()), control, &mut |own| {
            report(share * (done as f64 + f64::from(own)) / count);
        });
        match outcome {
            // Клип останется таким, каким он виден в окне, но ролик будет.
            Err(cache_making::Stop::Failed(reason)) => {
                eprintln!("export: {} не улучшен: {reason:?}", part.source.display());
                hopeless.insert(&part.source);
            }
            outcome => outcome?,
        }
    }
    shelf.look_again();
    Ok(if parts.is_empty() { 0.0 } else { share })
}

/// Дорисовывает плавные кадры, до которых редактор не дошёл. Рисуют другие процессы: кодер видеокарты терпит
/// только свежий. Отдаёт долю полосы, которую заняла работа.
fn draw_smooth(
    task: &ExportTask,
    timeline: &Timeline,
    settings: &ExportSettings,
    shelves: &Shelves,
    control: &Control,
    report: &mut dyn FnMut(f64),
) -> Result<f64, Stop> {
    let needs = timeline.frames_to_smooth(settings.range);
    let shelf = &shelves.smooth;
    let count = |needs: &[SmoothNeed]| needs.iter().map(|need| need.frames.len()).sum::<usize>();
    let whole = count(&needs);
    let ready = |shelf: &SmoothShelf| -> f64 {
        let shares = needs.iter();
        let ready = shares.map(|need| f64::from(shelf.share(need)) * need.frames.len() as f64);
        ready.sum::<f64>()
    };
    let start = ready(shelf);
    let left = (whole as f64 - start).max(1.0);
    let mut hopeless: Vec<PathBuf> = Vec::new();
    let mut spent = 0.0;
    loop {
        let can_draw = |need: &SmoothNeed| !hopeless.contains(&need.source);
        let Some(part) = shelf.lacking(&needs, settings.range.start, can_draw) else {
            return Ok(spent);
        };
        spent = SMOOTH_SHARE;
        let done_before = ready(shelf) - start;
        let size = part.frames.len() as f64;
        let order = CacheTask::Smooth {
            part: part.clone(),
            style: task.prepared,
        };
        let outcome = fill(&order, control, &mut |done| {
            report(SMOOTH_SHARE * (done_before + size * f64::from(done)) / left);
        });
        match outcome {
            // Без них соседние кадры смешиваются: так же клип выглядит и в окне.
            Err(cache_making::Stop::Failed(reason)) => {
                let file = part.source.display();
                eprintln!("export: плавные кадры {file} не нарисованы: {reason:?}");
                hopeless.push(part.source);
            }
            outcome => {
                outcome?;
                shelf.look_again();
            }
        }
    }
}

/// Дочищает голоса, до которых редактор не дошёл. В превью такая минута звучит с шумом, а в
/// готовый файл шум попасть не должен.
fn clean_voices(
    gpu: &Gpu,
    timeline: &Timeline,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Stop> {
    let needs = timeline.voices_to_clean(MediaTime::ZERO);
    if needs.is_empty() {
        return Ok(());
    }
    let neural = Neural::start(gpu.clone(), || {})
        .map_err(|error| format!("The voice cannot be cleaned: {error}"))?;
    Ok(clean_now(&neural, &needs, cancel, progress)?)
}

/// Имена материалов, которые слышны или видны в отрезке, но чьих файлов нет на месте.
/// Превью такие клипы пропускает, а в готовом файле тихая потеря недопустима.
fn lost_sources(
    project: &Project,
    plan: &PlaybackPlan,
    range: TimeRange,
    offline: &HashSet<MediaId>,
) -> Vec<String> {
    let mut lost = Vec::new();
    for source in lost_media(plan, range, offline) {
        let name = project
            .media_source(source)
            .map_or_else(String::new, |source| source.name().to_owned());
        if !lost.contains(&name) {
            lost.push(name);
        }
    }
    lost
}

/// Они же номерами, каждый один раз.
pub(crate) fn lost_media(
    plan: &PlaybackPlan,
    range: TimeRange,
    offline: &HashSet<MediaId>,
) -> Vec<MediaId> {
    let mut lost = Vec::new();
    sources_within(plan, plan.montage(), range, Side::Both, &mut |source| {
        if offline.contains(&source) && !lost.contains(&source) {
            lost.push(source);
        }
    });
    lost
}

fn settings(task: &ExportTask) -> ExportSettings {
    ExportSettings {
        path: task.output.clone(),
        publishing: task.publishing,
        range: MediaRange::new(
            MediaTime::from_ticks(task.start_ticks),
            MediaTime::from_ticks(task.end_ticks),
        ),
        size: PixelSize {
            width: task.width,
            height: task.height,
        },
        frame_rate: FrameRate {
            numerator: task.frame_rate_numerator,
            denominator: task.frame_rate_denominator,
        },
        container: match task.format.container {
            ExportContainer::Mp4 => Container::Mp4,
            ExportContainer::Mov => Container::Mov,
            ExportContainer::Mkv => Container::Mkv,
        },
        codec: match task.format.codec {
            ExportCodec::H264 => VideoCodec::H264,
            ExportCodec::Hevc => VideoCodec::Hevc,
            ExportCodec::Av1 => VideoCodec::Av1,
        },
        video_bit_rate: task.video_bit_rate,
        sound: task
            .audio_bit_rate
            .map_or(SoundTrack::None, |bit_rate| SoundTrack::Aac { bit_rate }),
    }
}

fn send(message: &HelperMessage) -> Result<(), String> {
    let line = to_line(message)?;
    let mut output = std::io::stdout().lock();
    output
        .write_all(line.as_bytes())
        .and_then(|()| output.flush())
        .map_err(|error| error.to_string())
}

#[cfg(test)]
#[path = "music_tests.rs"]
mod music_tests;
#[cfg(test)]
#[path = "order_tests.rs"]
mod order_tests;
#[cfg(test)]
#[path = "physics_tests.rs"]
mod physics_tests;
#[cfg(test)]
#[path = "unsteady_tests.rs"]
mod unsteady_tests;
#[cfg(test)]
#[path = "word_tests.rs"]
mod word_tests;

#[cfg(test)]
mod tests {
    use super::super::{queue::ExportQueue, request::tests::request};
    use super::*;
    use crate::{
        cache_making::same_as_window_tests::every_choice_reaches_the_helper, export::fake,
        model::project::TrackKind,
    };
    use media_engine::films::FilmStyle;

    /// Ролик собирают по тем же готовым копиям, что видны в окне: с другими настройками помощник их не нашёл бы.
    #[test]
    fn the_film_is_improved_the_way_the_window_shows_it() {
        let gpu = media_engine::test_support::gpu();
        every_choice_reaches_the_helper("export-looks", |project, window| {
            let mut queue = ExportQueue::alone(Box::new(fake::FakeRunner::default()), 1);
            let request = request(project, "/tmp/movie.mp4");
            queue
                .submit(request, project, FilmStyle::default(), window)
                .unwrap();
            let handed = ExportTask::new(queue.jobs()[0].snapshot(), Duration::MAX).unwrap();
            let text = serde_json::to_string(&handed).unwrap();
            let heard: ExportTask = serde_json::from_str(&text).unwrap();
            let project = heard.montage().unwrap();
            let (steadied, offline) = (ReadyPaths::default(), HashSet::new());
            let automation = SoundAutomation::default();
            let known = (&project, &Knowledge::default());
            let cancel = AtomicBool::new(false);
            let backstage = Backstage::new(
                &gpu,
                &heard,
                known,
                steadied,
                &offline,
                &automation,
                &cancel,
            );
            let coder = ExportCoder::ready_picture();
            let timeline = backstage.with_falls(&backstage.shelves, &coder).unwrap();
            (timeline, backstage.shelves)
        });
    }

    #[test]
    fn lost_files_are_named_once_and_only_when_they_are_used() {
        let project = super::super::request::tests::demo();
        let plan = PlaybackPlan::snapshot(&project).unwrap();
        let whole = TimeRange::new(Time::ZERO, project.content_duration()).unwrap();
        let video = project
            .tracks()
            .iter()
            .find(|track| track.kind() == TrackKind::Video && !track.clips().is_empty())
            .unwrap();
        let source = video.clips()[0].media_source().unwrap();
        let name = project.media_source(source).unwrap().name().to_owned();
        let offline = HashSet::from([source]);
        assert_eq!(lost_sources(&project, &plan, whole, &offline), [name]);
        assert!(lost_sources(&project, &plan, whole, &HashSet::new()).is_empty());
        let far = Time::from_ticks(whole.end().ticks() + 1);
        let after = TimeRange::new(whole.end(), far).unwrap();
        assert!(lost_sources(&project, &plan, after, &offline).is_empty());
    }
}
