//! Окно в покое: открыт проект, рука ничего не трогает. Здесь это настоящий отдельный процесс с настоящим движком; нет у него только экрана, поэтому
//! кадры, о которых окно просит, рисует сама проверка — и считает их вместе с пробуждениями потоков.
//!
//! О покое говорит система, а не часы: спящий поток не будят, как бы машина ни была занята.
#![cfg(target_os = "linux")]
use super::{
    black_box_desk::start_black_box,
    tests::{raw_input, run_frame_output},
    *,
};
use crate::{
    gpu_textures::{GpuSession, GpuTextures},
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Speed, TrackKind},
        time::{TICKS_PER_SECOND, Time, TimeRange},
    },
    painter::{Finish, Painter},
    project_file::encode,
    state::player::TransportAction,
    test_support::{DirectEdits as _, TempDir, tone},
};
use egui::Context;
use gpu::Format;
use media_engine::test_support::solid;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

/// Папка, в которой живёт окно соседнего процесса. Есть переменная — этот процесс и есть окно.
const FOLDER: &str = "FASTICREATOR_TEST_RESTING_WINDOW";
/// Что в окне открыто.
const OPEN: &str = "FASTICREATOR_TEST_RESTING_PROJECT";
/// Монтаж, у которого файлов на диске нет: делать впрок нечего, а спросить об этом хочется.
const LOST_FILES: &str = "lost-files";
/// Проект, у которого файлов сотни и все на месте: за каждым следят.
const MANY_FILES: &str = "many-files";
/// Только что открытое окно: проект пуст.
const NOTHING: &str = "nothing";
/// Монтаж с настоящими картинками: окну есть что показать и в библиотеке, и на дорожке, и в просмотре.
const WITH_PICTURE: &str = "with-picture";
/// Сколько картинок в его библиотеке: за один кадр окно просит не больше четырёх миниатюр.
const PICTURES: usize = 6;
/// Дольше этого окно не заполняют и на программной видеокарте.
const PATIENCE: Duration = Duration::from_secs(60);
/// Столько окно дочитывает и доигрывает своё после открытия.
const SETTLES: Duration = Duration::from_secs(6);
/// Столько смотрят на него спящее. Редкие взгляды на диск за это время успевает сделать каждый сторож, и не раз: на коротком отрезке один лишний взгляд менял бы ответ.
const WATCHED: Duration = Duration::from_secs(20);
/// Больше пробуждений в секунду на всю программу не бывает: это уже опрос.
const MOST_PER_SECOND: f64 = 1.0;

/// Окно и то, чем его будят.
struct Resting {
    app: EditorApp,
    context: Context,
    woken: Receiver<Instant>,
    began: Instant,
    /// Кто просил кадры и сколько их.
    asked: BTreeMap<String, u64>,
}

impl Resting {
    fn open(folder: PathBuf, project: &str) -> Self {
        let context = Context::default();
        crate::theme::fonts::install(&context);
        let (ask, woken) = channel();
        context.set_request_repaint_callback(move |asked| {
            // Окна уже нет — и рисовать некому.
            let _ = ask.send(Instant::now() + asked.delay);
        });
        let card = media_engine::test_support::gpu();
        let painter = Painter::new(card.clone(), Format::Rgba8, Finish::Repeatable).unwrap();
        let session = GpuSession {
            gpu: card,
            textures: Arc::new(GpuTextures::new(painter)),
            wake: Arc::new({
                let context = context.clone();
                move || context.request_repaint()
            }),
        };
        let settings = folder.join("workspace.toml");
        let request = StartRequest {
            fixture: (project == LOST_FILES).then_some(FixtureId::MixedMedia),
            workspace_path: Some(settings.clone()),
            project_path: [MANY_FILES, WITH_PICTURE]
                .contains(&project)
                .then(|| folder.join(FILM)),
        };
        let black_box = start_black_box(Some(&settings));
        let app = EditorApp::start(AppConfig::default(), request, session, black_box).unwrap();
        Self {
            app,
            context,
            woken,
            began: Instant::now(),
            asked: BTreeMap::new(),
        }
    }

    /// Живёт столько времени: рисует кадр, когда о нём просят, а остальное время спит, как настоящее окно.
    fn live(&mut self, length: Duration) {
        self.lives_until(length, |_| false);
    }

    /// То же, но не дольше, чем нужно, чтобы в окне стало так. `false` — так и не стало.
    fn lives_until(&mut self, length: Duration, is_so: impl Fn(&EditorApp) -> bool) -> bool {
        let until = Instant::now() + length;
        let mut paint_at = Instant::now();
        while Instant::now() < until {
            if is_so(&self.app) {
                return true;
            }
            if paint_at <= Instant::now() {
                let input = raw_input(Vec::new(), self.began.elapsed().as_secs_f64());
                let output = run_frame_output(&self.context, &mut self.app, input);
                let causes = self.context.repaint_causes().into_iter();
                let causes = causes.map(|cause| format!("кадр: {cause:?}")).next();
                let cause = causes.unwrap_or_else(|| "кадр по сроку".to_owned());
                *self.asked.entry(cause).or_default() += 1;
                // Просьбы, сделанные во время кадра, повторены в его ответе.
                while self.woken.try_recv().is_ok() {}
                let mut asked = output.viewport_output.values().map(|own| own.repaint_delay);
                let soonest = asked.next().unwrap_or(Duration::MAX);
                paint_at = Instant::now()
                    .checked_add(soonest)
                    .unwrap_or(until)
                    .min(until);
            }
            let left = paint_at.saturating_duration_since(Instant::now());
            if let Ok(at) = self.woken.recv_timeout(left) {
                paint_at = paint_at.min(at);
            }
        }
        is_so(&self.app)
    }

    /// Человек открыл проект и ничего не трогает: картинки доходят до экрана сами, сколько бы их ни было. Потом он один раз передвигает плейхед.
    fn fills_itself(&mut self) {
        let is_full = |app: &EditorApp| {
            let (library, strips) = (&app.library_media, &app.filmstrips);
            let mut sources = app.document().media_sources().iter();
            sources.all(|own| library.thumbnail(own.picture_key()).is_some())
                && strips.frame_count() > 0
                && !strips.has_pending()
                && app.frames.current().is_some()
                && !app.playback.awaits_frame()
        };
        assert!(
            self.lives_until(PATIENCE, is_full),
            "окно уснуло незаполненным: миниатюр {} из {PICTURES}, кадров на дорожке {}, ждёт кадра: {}",
            self.app.library_media.thumbnail_count(),
            self.app.filmstrips.frame_count(),
            self.app.playback.awaits_frame(),
        );
        self.live(SETTLES);
        let there = Time::from_ticks(3 * TICKS_PER_SECOND);
        self.app
            .apply_transport_action(TransportAction::Seek(there));
        let is_there = |app: &EditorApp| app.frames.current().is_some_and(|own| own.at() == there);
        assert!(
            self.lives_until(PATIENCE, is_there),
            "кадр под плейхедом нарисован, а окно спит"
        );
    }
}

/// Сколько раз засыпал каждый поток, кроме этого: {имя: раз}. Одинаковые имена складываются.
fn sleeps() -> BTreeMap<String, u64> {
    let own = std::fs::read_link("/proc/thread-self").unwrap();
    let mut sleeps = BTreeMap::new();
    for task in std::fs::read_dir("/proc/self/task").unwrap() {
        let folder = task.unwrap().path();
        // Поток мог кончиться, пока о нём читали.
        let Ok(status) = std::fs::read_to_string(folder.join("status")) else {
            continue;
        };
        if folder.file_name() == own.file_name() {
            continue;
        }
        let told = |name: &str| {
            let mut lines = status.lines();
            let line = lines.find_map(|line| line.strip_prefix(name));
            line.unwrap().trim().to_owned()
        };
        let times: u64 = told("voluntary_ctxt_switches:").parse().unwrap();
        *sleeps.entry(told("Name:")).or_default() += times;
    }
    sleeps
}

/// Не проверка, а само окно: соседняя запускает его отдельным процессом. Просто так оно ничего не делает.
#[test]
fn the_resting_window_itself() {
    let Some(folder) = std::env::var_os(FOLDER).map(PathBuf::from) else {
        return;
    };
    let project = std::env::var(OPEN).unwrap();
    let mut window = Resting::open(folder, &project);
    if project == WITH_PICTURE {
        window.fills_itself();
    }
    window.live(SETTLES);
    let before = sleeps();
    window.asked.clear();
    window.live(WATCHED);
    let mut woken = sleeps();
    for (name, times) in &mut woken {
        // Поток мог и кончиться, и тогда его засыпаний в сумме больше нет.
        *times = times.saturating_sub(before.get(name).copied().unwrap_or_default());
    }
    // Сам кадр — тоже пробуждение: за окно его рисует поток проверки, которого выше не считали.
    woken.append(&mut window.asked);
    let all: u64 = woken.values().sum();
    let often = all as f64 / WATCHED.as_secs_f64();
    let mut loudest: Vec<_> = woken.into_iter().filter(|(_, times)| *times > 0).collect();
    loudest.sort_by_key(|(_, times)| std::cmp::Reverse(*times));
    assert!(
        often <= MOST_PER_SECOND,
        "окно просыпается {often:.1} раза в секунду; за {WATCHED:?}: {loudest:?}"
    );
}

/// Имя файла проекта с сотнями файлов.
const FILM: &str = "film.fcreator";

/// Кладёт в папку три сотни звуков и проект, в библиотеке которого они все, а первый ещё и на монтаже.
fn put_many_files(folder: &TempDir) {
    const COUNT: usize = 300;
    let mut film = Project::new(Default::default());
    let length = Time::from_ticks(TICKS_PER_SECOND);
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let streams = MediaStreams::only(MediaKind::Audio);
    let sounds = folder.file("sounds");
    std::fs::create_dir_all(&sounds).unwrap();
    let made = (0..COUNT).map(|number| {
        let name = format!("step {number}.wav");
        let file = sounds.join(&name);
        std::fs::write(&file, tone(1.0, 0.5)).unwrap();
        let spec = MediaSourceSpec::new(&name, streams, length);
        film.add_source(spec.with_path(file.to_str().unwrap()))
            .unwrap()
    });
    let made: Vec<_> = made.collect();
    let track = film.add_track(TrackKind::Audio, "A1");
    let (kind, speed) = (MediaKind::Audio, Speed::NORMAL);
    let clip = ClipSpec::media_stream("step", made[0], kind, range, Time::ZERO, speed);
    film.add_clip(track, clip).unwrap();
    std::fs::write(folder.file(FILM), encode(&film).unwrap()).unwrap();
}

/// Кладёт в папку несколько картинок и проект, в библиотеке которого они все, а первая ещё и на монтаже. Картинки, а не видео: его кадры читает только настоящая
/// видеокарта, а просят и ждут их одинаково.
fn put_pictures(folder: &TempDir) {
    let mut film = Project::new(Default::default());
    let length = Time::from_ticks(6 * TICKS_PER_SECOND);
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let (kind, speed) = (MediaKind::Video, Speed::NORMAL);
    let made = (0..PICTURES).map(|number| {
        let name = format!("scene {number}.png");
        let file = folder.file(&name);
        std::fs::copy(solid("ff8000"), &file).unwrap();
        let spec = MediaSourceSpec::new(&name, MediaStreams::only(kind), length);
        film.add_source(spec.with_path(file.to_str().unwrap()))
            .unwrap()
    });
    let made: Vec<_> = made.collect();
    let track = film.add_track(TrackKind::Video, "V1");
    let clip = ClipSpec::media_stream("scene", made[0], kind, range, Time::ZERO, speed);
    film.add_clip(track, clip).unwrap();
    std::fs::write(folder.file(FILM), encode(&film).unwrap()).unwrap();
}

/// Запускает окно с этим проектом. Всё личное — в папке проверки: ни настроек, ни полок, ни кеша человека оно не видит.
fn window_with(project: &str, folder: &TempDir) -> Child {
    let mut window = Command::new(std::env::current_exe().unwrap());
    let itself = "app::rest_tests::the_resting_window_itself";
    window.args(["--exact", itself, "--nocapture"]);
    window.env(FOLDER, folder.path()).env(OPEN, project);
    engine::test_program::lives_in(&mut window, folder.path());
    window.stdout(Stdio::piped()).stderr(Stdio::piped());
    window.spawn().unwrap()
}

#[test]
fn a_window_without_work_does_not_wake_up() {
    // Смотрят на все сразу: спящие друг другу не мешают.
    let windows = [LOST_FILES, NOTHING, MANY_FILES, WITH_PICTURE].map(|project| {
        let folder = TempDir::new("window-at-rest");
        match project {
            MANY_FILES => put_many_files(&folder),
            WITH_PICTURE => put_pictures(&folder),
            _ => {}
        }
        (project, window_with(project, &folder), folder)
    });
    let told = windows.map(|(project, window, _folder)| {
        let output = window.wait_with_output().unwrap();
        let told = String::from_utf8_lossy(&output.stderr).into_owned();
        (!output.status.success()).then(|| format!("{project}: {told}"))
    });
    let restless: Vec<String> = told.into_iter().flatten().collect();
    assert!(restless.is_empty(), "{}", restless.join("\n"));
}
