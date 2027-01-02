//! Подставные исполнители служб: окно и служба без окна проверяются с ними без сети, без ожиданий и без настоящих моделей.
use super::{
    Afresh, Choices, Chosen, DraftBook, Examine, Examined, KnownModels, ModelShelf, Tools,
    attention::Attention, tools::Memory, underway::Steps,
};
use crate::{
    cache_making::fake::FakeMaker,
    effect_trial::{Judge, fake::FakeJudge},
    engine::{
        ahead::{KnownFrames, KnownProxies, timeline_of},
        cache_care::CacheCare,
        cache_gate::CacheGates,
        mask_making::fake::{FakeMaskMaking, MakingProgress},
        models::{ModelLibrary as _, fake::FakeModels},
        object_tracking::fake::FakeObjectTracking,
        ports::{Kit, ShotAsk, ShotTones, Workshop},
        provider::examine_until,
        shelves::{FootageLooks, Shelves},
        speech::fake::FakeSpeech,
        steady_making::fake::{FakeSteadyMaking, SteadyProgress},
    },
    export::ExportDesk,
    media::simulated_report,
    model::{
        ids::{ClipId, EffectId, MediaId, TrackId},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind},
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    session::services::{
        ahead::{
            Ahead, Judging, Makers, Making,
            physics::{
                place::NoHome,
                recorder::fake::{Folders, Paper, Settled},
            },
            unseen::Assembling,
        },
        media::{ChosenForMedia, Means, Media, NewDrawing, cache::CacheRules, fake::FakeVoices},
        objects::{
            ObjectChoices, ObjectMeans, Objects, Seeking,
            aim::fake::FakeSight,
            masks::{Coverer, Cutter, Hire, MaskTools, cutting::Cutting},
            matching::{ShotEye, ShotMeans},
            networks::Searching,
            steady::{SteadyMeans, Student},
        },
    },
    spoken::gaps::GapRules,
    test_support::DirectEdits as _,
    workspace::{ProxySettings, RenderCacheSettings, TrackingSettings},
};
use color::signal::{ToneStep, Tones, chroma, luma};
use document::file_stamp::ContentMark;
use kernel::reasons;
use media_engine::{
    Gpu, Neural,
    cutouts::MakingOrder,
    error::EngineError,
    steady::{Filmed, Steadied, SteadyNeed, SteadyWatch, Studied},
    test_support::media,
    time::MediaTime,
    tracking::{Sighting, TrackOrder, Trust},
};
use model_store::Presence;
use projection::Quad;
use protocol::{Refusal, RefusalCode};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Файл с таким словом в имени читают, пока не остановят.
pub const ENDLESS: &str = "endless";

/// Настоящий файл читает по-настоящему, а о выдуманном рассказывает по его имени.
pub fn examine_by_name() -> Examine {
    Arc::new(|path, steps| {
        Examined::reading(path, || {
            // Чтение, которое не кончается, пока не велят остановиться.
            while path.as_str().contains(ENDLESS) && !steps.should_stop() {
                std::thread::sleep(Duration::from_millis(1));
            }
            if Path::new(path.as_str()).exists() {
                let still_duration = Time::from_ticks(TICKS_PER_SECOND);
                return examine_until(path, still_duration, move || steps.should_stop());
            }
            Ok(simulated_report(path))
        })
    })
}

/// Чем кончается чтение файла в проверке окна.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FileAnswer {
    /// Настоящий файл прочитан, а о выдуманном рассказано по его имени.
    #[default]
    Read,
    /// О любом рассказано по его имени, что бы в нём ни лежало.
    Named,
    Unreadable,
    /// Ответа нет, пока чтение не бросят или пока проверка не передумает.
    Silent,
}

/// Чтение файлов, которым распоряжается проверка. Копия — то же самое чтение.
#[derive(Clone, Default)]
pub struct FakeFiles(Arc<Mutex<Reading>>);

#[derive(Default)]
struct Reading {
    answer: FileAnswer,
    /// Файл с таким словом в имени ждёт, что бы ни отвечали об остальных.
    held: Option<String>,
}

impl FakeFiles {
    fn reading(&self) -> std::sync::MutexGuard<'_, Reading> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> FileAnswer {
        self.reading().answer
    }

    pub fn answer(&self, answer: FileAnswer) {
        self.reading().answer = answer;
    }

    /// Задерживает файлы с таким словом в имени. `None` — больше никого.
    pub fn hold(&self, name: Option<&str>) {
        self.reading().held = name.map(str::to_owned);
    }

    fn holds(&self, path: &crate::media::MediaPath) -> bool {
        let reading = self.reading();
        let held = reading.held.as_deref();
        reading.answer == FileAnswer::Silent
            || held.is_some_and(|held| path.as_str().contains(held))
    }

    pub fn examine(&self) -> Examine {
        let (own, usual) = (self.clone(), examine_by_name());
        Arc::new(move |path, steps| {
            while own.holds(path) {
                if steps.should_stop() {
                    return Err(EngineError::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            if own.now() == FileAnswer::Unreadable {
                return Err(EngineError::Decode {
                    path: path.as_str().into(),
                    reason: "так велела проверка".into(),
                });
            }
            if own.now() == FileAnswer::Named {
                return Examined::reading(path, || Ok(simulated_report(path)));
            }
            usual(path, steps)
        })
    }
}

/// Мастерская без видеокарты: сводить звук в ней можно, а рисовать — нет.
#[derive(Default)]
pub struct NoCard {
    /// Стоит на пороге: так проверка ловит звуковую работу посередине.
    pub gate: Option<Gate>,
    /// Полок тоже не дают.
    pub has_no_shelves: bool,
}

impl Workshop for NoCard {
    fn kit(&self) -> Result<Kit, Refusal> {
        Err(Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE))
    }

    fn shelves(&self) -> Result<Shelves, Refusal> {
        if let Some(gate) = &self.gate {
            gate.pass();
        }
        if self.has_no_shelves {
            return Err(Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE));
        }
        Ok(Shelves::within("/nonexistent"))
    }

    fn ready(&self) -> Result<(), Refusal> {
        self.kit().map(drop)
    }
}

/// Двенадцать секунд тихого прерывистого голоса.
pub fn voice() -> PathBuf {
    media(
        "works-voice.wav",
        "-f lavfi -i aevalsrc='0.02*sin(2*PI*300*t)*lt(mod(t,0.7),0.5)*lt(mod(t,8),4)':s=48000:d=12 -ac 2 -c:a pcm_f32le",
    )
}

/// Три секунды звука: двенадцати секундам монтажа их мало.
pub fn short_voice() -> PathBuf {
    media(
        "works-short.wav",
        "-f lavfi -i sine=frequency=300:duration=3:sample_rate=48000 -ac 2 -c:a pcm_f32le",
    )
}

/// Файл ролика «street.mp4». Предмет в проверках ищут подставные, и кадров в нём нет, но на диске он лежит: о файле, которого нет, службе не сказать, тот ли он. Один на все прогоны, как и
/// остальные файлы проверок.
pub fn film_without_frames() -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-media/without-frames");
    let file = folder.join("street.mp4");
    if !file.exists() {
        std::fs::create_dir_all(&folder).unwrap();
        // Проверки идут разом: имя появляется, только когда файл уже целый.
        let own = (std::process::id(), std::thread::current().id());
        let unfinished = folder.join(format!("{own:?}.draft"));
        std::fs::write(&unfinished, vec![1; 300_000]).unwrap();
        std::fs::rename(&unfinished, &file).unwrap();
    }
    file
}

/// Монтаж, в котором говорит этот голос, номер его файла и дорожки.
pub fn spoken_film() -> (Project, MediaId, TrackId) {
    spoken_film_from(&voice())
}

/// То же, а файл голоса ищут здесь.
pub fn spoken_film_from(voice: &Path) -> (Project, MediaId, TrackId) {
    film_of_voice(voice, ContentMark::at(voice))
}

/// То же в проекте, записанном до того, как файлы стали узнавать по примете.
pub fn older_spoken_film_from(voice: &Path) -> (Project, MediaId, TrackId) {
    film_of_voice(voice, None)
}

fn film_of_voice(voice: &Path, mark: Option<ContentMark>) -> (Project, MediaId, TrackId) {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND * 12)).unwrap();
    let streams = MediaStreams::only(MediaKind::Audio);
    let spec = MediaSourceSpec::new("voice.wav", streams, range.end());
    let spec = spec.with_path(voice.to_str().unwrap()).with_mark(mark);
    let media = project.add_source(spec).unwrap();
    let track = project.add_track(TrackKind::Audio, "A1");
    let clip = ClipSpec::media_stream(
        "voice",
        media,
        MediaKind::Audio,
        range,
        Time::ZERO,
        Speed::NORMAL,
    );
    project.add_clip(track, clip).unwrap();
    (project, media, track)
}

/// То же, а рядом с голосом громкая музыка: балансу есть что делать с обеими дорожками.
pub fn spoken_film_with_music() -> Project {
    let (mut project, _, _) = spoken_film();
    let song = media(
        "works-music.wav",
        "-f lavfi -i aevalsrc='0.4*sin(2*PI*220*t)+0.3*sin(2*PI*330*t)':s=48000:d=12 -ac 2 -c:a pcm_f32le",
    );
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND * 12)).unwrap();
    let streams = MediaStreams::only(MediaKind::Audio);
    let spec = MediaSourceSpec::new("music.wav", streams, range.end());
    let spec = spec
        .with_path(song.to_str().unwrap())
        .with_mark(ContentMark::at(&song));
    let media = project.add_source(spec).unwrap();
    let track = project.add_track(TrackKind::Audio, "A2");
    let clip = ClipSpec::media_stream(
        "music",
        media,
        MediaKind::Audio,
        range,
        Time::ZERO,
        Speed::NORMAL,
    );
    project.add_clip(track, clip).unwrap();
    project
}

/// Плёнки кеша «пишет» этот исполнитель: события придумывает проверка.
pub fn making(maker: &FakeMaker) -> Making {
    let maker = maker.clone();
    Arc::new(move |task, _, minder, say| maker.make(task, minder, say))
}

/// Проект с этим фильмом, который лежит в мастерской и никуда не переезжает.
pub fn settled(folders: &Folders, film: Project) -> Settled {
    Settled {
        folder: Some(folders.beside("film.fcreator")),
        film,
    }
}

/// Подставные исполнители служб, которые готовят впрок: любой эффект исправен, а помощник кеша справляется сразу.
pub fn makers() -> Makers {
    Makers {
        judging: judging(&FakeJudge::passing()),
        making: making(&FakeMaker::obedient()),
        recorder: Paper::default().recorder(),
        assembling: assembling(),
    }
}

/// Монтаж собирают без видеокарты: ни физики, ни звука в нём нет.
pub fn assembling() -> Assembling {
    Arc::new(|frozen, place, underway| {
        let seen = frozen.document.seen_from(place, &frozen.knowledge);
        let shelves = underway.tools().workshop.shelves()?;
        let montage = timeline_of(&seen.unwrap(), &shelves);
        Ok(montage.unwrap())
    })
}

/// Эффекты пробует этот судья.
pub fn judging<Own: Judge + Clone + 'static>(judge: &Own) -> Judging {
    let judge = judge.clone();
    Arc::new(move |_| Ok(Box::new(judge.clone())))
}

/// Монтаж с вырезанным предметом, и клип, на котором он вырезан.
pub fn cut_film() -> (Project, ClipId) {
    let (scene, film, _) = crate::session::services::objects::trials::cut_film();
    (film, scene.clip)
}

/// То же, а поверх голоса титр: на звуковой клип эффекта картинки не положить.
pub fn titled_film() -> (Project, ClipId) {
    let (mut project, _, _) = spoken_film();
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(TICKS_PER_SECOND)).unwrap();
    let title = ClipSpec::text("Гость", "Гость", range);
    let clip = project.add_clip(track, title).unwrap();
    (project, clip)
}

/// Предметы, которые ищет этот подставной трекер. Ход поиска задаёт проверка, а служба ведёт себя с ним как с настоящим: рассказывает о каждом кадре и слышит, что он
/// больше не нужен.
pub fn objects(tracker: &FakeObjectTracking) -> Objects {
    Objects::new(object_means(tracker), &CacheGates::default())
}

/// То же, но кеш назовёт тот, кто собирает службы.
pub fn object_means(tracker: &FakeObjectTracking) -> ObjectMeans {
    let tracker = tracker.clone();
    ObjectMeans::default().sought_by(Arc::new(move |order, seeking| {
        let number = tracker.begin(order.clone());
        let ended = follow_fake(&tracker, number, seeking);
        let mut state = tracker.state();
        state.orders.remove(&number);
        state.progress.remove(&number);
        ended.map_err(|error| seeking.failed(&error))
    }))
}

fn follow_fake(
    tracker: &FakeObjectTracking,
    number: u64,
    seeking: &Seeking<'_>,
) -> Result<(), EngineError> {
    let mut told = 0;
    while seeking.is_wanted() {
        let progress = tracker.state().progress.get(&number).cloned();
        let progress = progress.ok_or(EngineError::Cancelled)?;
        for sighting in progress.sightings.iter().skip(told) {
            seeking.sees(sighting, progress.share);
        }
        told = told.max(progress.sightings.len());
        if let Some(outcome) = progress.outcome {
            return outcome;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Err(EngineError::Cancelled)
}

/// Маски и накидки, которые делает вот этот. Ход задаёт проверка, а служба ведёт себя с ним как с настоящим: слышит долю и спрашивает, нужно ли ещё.
pub fn masks(making: &FakeMaskMaking) -> MaskTools {
    MaskTools::made_by(cutter(making), coverer(making))
}

pub fn cutter(making: &FakeMaskMaking) -> Hire<Cutter> {
    let making = making.clone();
    Arc::new(move |_| {
        let making = making.clone();
        Ok(Box::new(move |need, manner, is_wanted, report| {
            {
                let mut state = making.state();
                state.begun.push(need.clone());
                state.cutting.push((need.clone(), manner));
            }
            let ended = make_fake(|| making.state().progress.clone(), &mut |share| {
                share.into_iter().for_each(report);
                making.state().steps += 1;
                is_wanted()
            });
            making.state().cutting.retain(|(own, _)| own != need);
            ended
        }))
    })
}

pub fn coverer(making: &FakeMaskMaking) -> Hire<Coverer> {
    let making = making.clone();
    Arc::new(move |_| {
        let making = making.clone();
        Ok(Box::new(move |veil, watch| {
            let own = Arc::new(veil.clone());
            making.state().veiling.push(own.clone());
            let ended = make_fake(|| making.state().veil_progress.clone(), &mut |share| {
                watch(share.unwrap_or(0.0))
            });
            making.state().veiling.retain(|veil| *veil != own);
            ended
        }))
    })
}

/// Тот же исполнитель, но первому, кто за ним пришёл, отказывают: видеокарты нет. С отказом тот стоит у ворот, пока проверка их не откроет.
pub fn refused_once<Worker: 'static>(hire: Hire<Worker>, refusing: &Gate) -> Hire<Worker> {
    let (refusing, is_refused) = (refusing.clone(), AtomicBool::default());
    Arc::new(move |underway| {
        if is_refused.swap(true, Ordering::SeqCst) {
            return hire(underway);
        }
        refusing.pass();
        Err(Refusal::new(RefusalCode::Failed).because(reasons::ENGINE_NOT_HERE))
    })
}

/// Предметы, маски и накидки, за которыми дело не стоит: всё готово сразу.
pub fn prompt_objects() -> ObjectMeans {
    let making = FakeMaskMaking::default();
    make_at_once(&making);
    object_means(&prompt_tracker())
        .masked_by(masks(&making))
        .steadied_by(prompt_steady())
        .measured_by(shots(&prompt_shots()))
        .seen_by(prompt_sight().means())
}

/// Взгляд на кадр, где видно одно лицо, а под любой точкой лежит вещь.
fn prompt_sight() -> FakeSight {
    let sight = FakeSight::default();
    show_a_face(&sight.faces);
    show_a_thing(&sight.things);
    sight
}

/// Вещь и её часть. Предлагают вещь целиком.
pub fn show_a_thing(things: &crate::engine::object_finding::fake::FakeObjectFinding) {
    things.will_find(&[0.2, 0.6], 1);
}

/// Одно лицо правее середины картинки: угол и размер в долях её сторон.
pub fn show_a_face(faces: &crate::engine::face_finding::fake::FakeFaceFinding) {
    faces.will_find(&[([0.6, 0.4], [0.1, 0.2])]);
}

/// То же от исполнителя, который уже есть у окна.
pub fn make_at_once(making: &FakeMaskMaking) {
    let mut state = making.state();
    state.progress = Some(MakingProgress::Ready);
    state.veil_progress = Some(MakingProgress::Ready);
}

/// Кто изучает камеру по воле проверки.
pub fn steady(making: &FakeSteadyMaking) -> SteadyMeans {
    let making = making.clone();
    Arc::new(move |_| Ok(Box::new(FakeStudent(making.clone()))))
}

/// Тот, у кого всякая тряска убирается сразу.
pub fn prompt_steady() -> SteadyMeans {
    let making = FakeSteadyMaking::default();
    steady_at_once(&making);
    steady(&making)
}

/// То же от исполнителя, который уже есть у окна.
pub fn steady_at_once(making: &FakeSteadyMaking) {
    let path = Steadied::shifted([0.0; 2], 1.0, None);
    making.state().progress = Some(SteadyProgress::Ready(Arc::new(path)));
}

struct FakeStudent(FakeSteadyMaking);

impl Student for FakeStudent {
    fn measure(&mut self, filmed: &Filmed, watch: &mut SteadyWatch<'_>) -> Result<(), EngineError> {
        self.0.state().measured.push(filmed.clone());
        let crashes = self.0.state().crashes;
        assert!(!crashes, "так падает счёт");
        if let Some(why) = self.0.state().unmeasurable.clone() {
            return Err(why);
        }
        loop {
            // Спрашивают без замка: проверка в это время меняет ответ.
            let measuring = self.0.state().measuring;
            let Some(share) = measuring else {
                return Ok(());
            };
            if !watch(share) {
                return Err(EngineError::Cancelled);
            }
            self.0.state().steps += 1;
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn answer(
        &mut self,
        need: &SteadyNeed,
        watch: &mut SteadyWatch<'_>,
    ) -> Result<Studied, EngineError> {
        self.0.state().asked.push(need.clone());
        let crashes = self.0.state().crashes;
        assert!(!crashes, "так падает ответ");
        loop {
            let progress = self.0.state().progress.clone();
            let share = match progress {
                None => 0.0,
                Some(SteadyProgress::Working(share)) => share,
                Some(SteadyProgress::Failed(error)) => return Err(error),
                Some(SteadyProgress::Ready(steadied)) => {
                    // Без просьбы о краях не хватать нечего.
                    let lacks = match need.fill {
                        Some(_) => self.0.state().lacking.clone(),
                        None => Vec::new(),
                    };
                    return Ok(Studied { steadied, lacks });
                }
            };
            if !watch(share) {
                return Err(EngineError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Планы, цвет которых задаёт проверка. Копия — о тех же самых.
#[derive(Clone, Default)]
pub struct FakeShots(Arc<Mutex<ShotsState>>);

#[derive(Default)]
pub struct ShotsState {
    /// О чём спрашивали, по порядку: клип, миг и правка, до которой на него смотрят.
    pub asked: Vec<(ClipId, Time, Option<EffectId>)>,
    /// Левая и правая половина каждого плана. `None` — видеокарта ещё не ответила.
    pub painted: Option<[[u8; 3]; 2]>,
}

impl FakeShots {
    pub fn state(&self) -> MutexGuard<'_, ShotsState> {
        self.0.lock().unwrap()
    }
}

/// Планы, которые меряются сразу.
pub fn prompt_shots() -> FakeShots {
    let shots = FakeShots::default();
    measure_at_once(&shots);
    shots
}

/// То же от того, кто уже есть у окна: план холодный.
pub fn measure_at_once(shots: &FakeShots) {
    shots.state().painted = Some([[30, 40, 60], [150, 170, 200]]);
}

/// Цвет планов говорит этот.
pub fn shots(shots: &FakeShots) -> ShotMeans {
    let shots = shots.clone();
    Arc::new(move |underway| {
        let (shots, steps) = (shots.clone(), underway.steps());
        Ok(Box::new(FakeEye { shots, steps }))
    })
}

struct FakeEye {
    shots: FakeShots,
    steps: Steps,
}

impl ShotEye for FakeEye {
    fn measure(&mut self, ask: &ShotAsk<'_>) -> Result<ShotTones, Refusal> {
        let asked = (ask.clip, ask.at, ask.before);
        self.shots.state().asked.push(asked);
        while !self.steps.should_stop() {
            // Спрашивают без замка: проверка в это время меняет ответ.
            let painted = self.shots.state().painted;
            if let Some(halves) = painted {
                return Ok(ShotTones {
                    tones: tones_of(halves),
                    lacking: Vec::new(),
                });
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(Refusal::new(RefusalCode::Cancelled))
    }
}

/// То, что насчитала бы видеокарта на картинке из двух таких половин. Чёрных точек она не считает.
pub fn tones_of(halves: [[u8; 3]; 2]) -> Tones {
    let mut steps = vec![ToneStep::default(); 256];
    for half in halves.into_iter().filter(|half| *half != [0; 3]) {
        let color = half.map(|part| f32::from(part) / 255.0);
        let step = &mut steps[(luma(color) * 255.0) as usize];
        step.points += 1.0;
        for (sum, part) in step.color.iter_mut().zip(color) {
            *sum += f64::from(part);
        }
        let tint = chroma(color).map(|part| f64::from(part * part));
        step.tint += tint[0] + tint[1];
    }
    Tones::of_steps(steps)
}

/// `step` слышит долю, если она есть, и отвечает, нужно ли ещё.
fn make_fake(
    progress: impl Fn() -> Option<MakingProgress>,
    step: &mut dyn FnMut(Option<f32>) -> bool,
) -> Result<(), EngineError> {
    loop {
        let share = match progress() {
            None => None,
            Some(MakingProgress::Working(share)) => Some(share),
            Some(MakingProgress::Ready) => return Ok(()),
            Some(MakingProgress::Failed(error)) => return Err(error),
        };
        if !step(share) {
            return Err(EngineError::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Трекер, который отвечает сразу: предмет на каждом кадре там же, где его обвели, только едет вправо на сотую долю картинки в секунду.
pub fn prompt_tracker() -> FakeObjectTracking {
    let tracker = FakeObjectTracking::default();
    answer_at_once(&tracker);
    tracker
}

/// То же от трекера, который уже есть у окна.
pub fn answer_at_once(tracker: &FakeObjectTracking) {
    tracker.state().answers = Some(sliding);
}

/// Кадров в секунду у подставного видео.
const FRAMES_PER_SECOND: i64 = 30;

fn sliding(order: &TrackOrder) -> Vec<Sighting> {
    let step = media_engine::time::TICKS_PER_SECOND / FRAMES_PER_SECOND;
    let frames = order.span.start.ticks() / step..order.span.end.ticks() / step;
    let sighting = |frame| {
        let from = MediaTime::from_ticks(frame * step);
        let passed = from.as_secs_f64() - order.at.as_secs_f64();
        let [x, y] = order.outline.center;
        let center = [x + 0.01 * passed, y];
        Sighting {
            from,
            center,
            scale: 1.0,
            rotation_degrees: 0.0,
            surface: Quad::upright(center, order.outline.size),
            is_surface_sure: true,
            trust: Trust::Sure,
        }
    };
    frames.map(sighting).collect()
}

/// Память о моделях, которых здесь нет.
pub fn known_models() -> KnownModels {
    ModelShelf::new(Arc::new(FakeModels::default()))
        .known()
        .clone()
}

/// Библиотека, где уже есть модели, которые вырезают предметы.
pub fn library_for_masks() -> FakeModels {
    let library = FakeModels::default();
    let cutting = settings().now().objects.cutting;
    for model in cutting.networks(library.catalogue()) {
        library.put(&model.id, Presence::Ready);
    }
    library
}

/// Память о такой библиотеке: на диск уже сходили.
pub fn models_for_masks() -> ModelShelf {
    let shelf = ModelShelf::new(Arc::new(library_for_masks()));
    shelf.look_at_all();
    shelf
}

/// Инструменты служб над этой мастерской. Моделей здесь нет, файлы — какие назовут, а любой эффект исправен.
pub fn tools(workshop: Arc<dyn Workshop>, exports: &ExportDesk) -> Tools {
    let attention = Attention::new(exports.clone());
    let cache = CacheCare::of("/nonexistent".into());
    let afresh = Afresh::default();
    Tools {
        ahead: Ahead::new(
            makers(),
            (KnownProxies::absent(), KnownFrames::absent()),
            Arc::new(NoHome),
            cache.gates(),
            &attention,
        ),
        objects: Objects::new(ObjectMeans::default(), cache.gates()),
        workshop,
        models: ModelShelf::new(Arc::new(FakeModels::default())),
        examine: examine_by_name(),
        heard: Default::default(),
        attention,
        drafts: DraftBook::at("/nonexistent/drafts".into()),
        media: Media::new(
            Means {
                fonts: crate::drawings::fonts_with(None),
                cache,
                cleaner: FakeVoices::default().cleaner(),
                ear: Arc::new(FakeSpeech::default()),
                bin: crate::session::services::media::fake::bin(),
            },
            &afresh,
        ),
        afresh,
    }
}

/// Память этих инструментов: спрашивают службу над ней.
pub fn memory(tools: &Tools) -> Memory {
    tools.memory()
}

/// Настройки, каких никто не менял.
pub fn settings() -> Choices {
    Choices::of(|| Chosen {
        calm: Duration::ZERO,
        looks: FootageLooks::usual(),
        proxies: ProxySettings::default().rules(),
        ahead: RenderCacheSettings::default().rules(),
        physics_folder_wait: Duration::from_secs(20),
        media: ChosenForMedia {
            new_drawing: NewDrawing {
                share: 0.5,
                length: Time::from_ticks(3 * TICKS_PER_SECOND),
                follows_file: true,
            },
            tables_follow_files: true,
            files_checked_every: Duration::from_millis(5),
            cache: CacheRules {
                limit: u64::MAX,
                keep_outdated: None,
                keep_unused: None,
            },
            speech_model: None,
            gaps: GapRules {
                shortens_pauses: true,
                longer_than: Time::from_ticks(TICKS_PER_SECOND),
                leave: Time::from_ticks(TICKS_PER_SECOND / 4),
                cuts_hums: true,
            },
        },
        objects: ObjectChoices {
            aiming: TrackingSettings::default().aiming(),
            searching: Searching {
                network: None,
                pace: None,
            },
            cutting: Cutting {
                starts_at_once: true,
                order: MakingOrder::Whole,
                holder: None,
                edge: None,
                detail: 1080,
                soft_reach: 0.03,
                hair_reach: 0.06,
                hardness: 0.85,
                fix_blend: 0.3,
            },
            shelf_limit: u64::MAX,
            files_checked_every: Duration::from_millis(5),
        },
    })
}

/// Видеокарта проверок и очередь её нейросетей.
pub fn card() -> (Gpu, Neural) {
    let gpu = media_engine::test_support::gpu();
    let neural = Neural::start(gpu.clone(), || {});
    (gpu, neural.unwrap())
}

/// Ворота посреди работы: она доходит до них и стоит, пока проверка не откроет.
#[derive(Clone, Default)]
pub struct Gate(Arc<(Mutex<Passed>, Condvar)>);

#[derive(Default)]
struct Passed {
    is_reached: bool,
    is_open: bool,
}

impl Gate {
    fn change(&self, how: impl FnOnce(&mut Passed)) {
        let (passed, moved) = &*self.0;
        how(&mut passed.lock().unwrap_or_else(PoisonError::into_inner));
        moved.notify_all();
    }

    fn wait(&self, ready: impl Fn(&Passed) -> bool) {
        let (passed, moved) = &*self.0;
        let passed = passed.lock().unwrap_or_else(PoisonError::into_inner);
        let waited = moved.wait_timeout_while(passed, PATIENCE, |passed| !ready(passed));
        let (passed, waited) = waited.unwrap_or_else(PoisonError::into_inner);
        drop(passed);
        assert!(!waited.timed_out(), "у ворот так и не дождались");
    }

    /// Работа дошла и ждёт.
    pub fn pass(&self) {
        self.change(|passed| passed.is_reached = true);
        self.wait(|passed| passed.is_open);
    }

    pub fn wait_for_work(&self) {
        self.wait(|passed| passed.is_reached);
    }

    /// Дошла ли уже. Сюда доходят не всегда, и ждать этого до самого срока незачем.
    pub fn is_reached(&self) -> bool {
        let (passed, _) = &*self.0;
        let passed = passed.lock();
        passed.unwrap_or_else(PoisonError::into_inner).is_reached
    }

    pub fn open(&self) {
        self.change(|passed| passed.is_open = true);
    }
}
