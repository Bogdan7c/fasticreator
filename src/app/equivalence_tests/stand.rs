//! Стенд: четыре исполнителя одного намерения и один наблюдатель на всех. Наблюдатель смотрит на ядро исполнителя теми же
//! просьбами, что и любой клиент, поэтому разница в увиденном — разница в сделанном, а не в способе смотреть.
use super::{
    eye::{Eye, Media, QUIET},
    numbers::{Requests, Senders},
    shelf::Shelved,
    speaker::*,
    start::Start,
    *,
};
use crate::editor::{DocumentOrigin, SaveState};
use crate::session::works::{
    DraftBook, Tools,
    fake::{self, card},
};
use crate::widgets::words::OtherWords;
use crate::workspace::{PanelId, WorkspaceAction};
use crate::{
    app::{
        door_tests::{Bench, saves_only_when_asked},
        editing_tests::Window,
    },
    engine::{
        format_trials::FormatTrials,
        ports::{LentCard, WindowCard},
        shelves::Shelves,
    },
    export::{ExportDesk, HelperProcess},
    project_file::{AtomicProjectWriter, ProjectRecord, load_document, save_document},
    serve::{Headless, grants_of_the_stand},
    session::{
        ClientSettings, EnginePorts, ProgramPorts,
        project::{Beside, ProjectActions, ProjectHome, ReplacesItself},
        services::objects::Objects,
        window::NoWindow,
    },
    shelves::{ShelvesHome, ShelvesPort},
    test_support::TempDir,
    workspace::{SettingsHome, SettingsKeeper, SettingsPort, as_asked},
};
use client::{Client, Entrance, Local, Settings};
use egui::{Key, Modifiers};
use kernel::{Arrival, DiskFiles, Host, Opened, Rights, Standing, names_a_place};
use media_engine::test_support::gpu;
use model_store::Presence;
use protocol::{
    ClientKind, ClientName, ConnectorId, Decision, Delivery, Grant, Greeting, Place, Revision,
    Right, Scope,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

/// Дольше этого здесь ничего не ждут.
pub(super) const PATIENCE: Duration = Duration::from_secs(60);

/// Кроме кадров у границ клипов (см. [`moments`]) берут посреди каждой половины секунды стартового проекта и за его концом, где ждут отказа: правка в любом месте и
/// перемена длины попадают под взгляд. Маленький кадр считается быстро, а надпись и фигура на нём видны.
pub(super) const FRAMES_AT: [&str; 9] = [
    "0.25s", "0.75s", "1.25s", "1.75s", "2.25s", "2.75s", "3.25s", "3.75s", "4.25s",
];
const FRAME_WIDTH: u32 = 320;
const FRAME_HEIGHT: u32 = 180;
/// Звук — весь стартовый проект и секунда за его концом.
pub(super) const SOUND_FRAMES: u32 = 5 * 48_000;

/// Права сверх правки монтажа: часть намерений меняет настройки и полки, часть читает и пишет файлы, одно выводит видео, одно пробует кодеры, и одно — чужой эффект. Папка не названа: человеку в окне открыта любая.
pub(super) const SETS_UP: [Right; 8] = [
    Right::ChangeSettings,
    Right::ChangeShelves,
    Right::Export,
    Right::ReadFiles,
    Right::WriteFiles,
    Right::Engineering,
    Right::CompileShaders,
    // Недописанную запись голоса возвращает тот, кому доверили микрофон.
    Right::Microphone,
];

/// Как выглядит окно у исполнителя.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    Usual,
    /// Кнопки и пункты меню названы другими словами.
    OtherWords,
    /// Инспектор убран с экрана: ручек клипа под рукой нет.
    NoInspector,
}

/// Кто исполняет намерение.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// Человек: щелчки и клавиши в окне.
    Hand,
    /// Программа через канал открытого окна.
    Program,
    /// Программа через канал службы без окна.
    Service,
    /// Прямой вызов ядра.
    Kernel,
}

pub(super) const WAYS: [Way; 4] = [Way::Hand, Way::Program, Way::Service, Way::Kernel];

enum Actor {
    Hand(Window),
    Program(Bench, Client),
    Service(Headless, Client),
    Kernel {
        host: Host,
        driver: Direct,
        _bare: Box<Bare>,
    },
}

/// Исполнитель со своей копией стартового проекта и наблюдатель за его ядром.
pub(super) struct Stage {
    actor: Actor,
    eye: Eye,
    /// Кем записывают авторство веток, заведённых этим исполнителем. `None` — человеком.
    author: Option<String>,
    /// Пока стенд жив, подписи подменены, если он так одет.
    words: Option<OtherWords>,
    /// Свои файлы исполнителя: проект, который он открыл, и снимки документа наблюдателя.
    folder: TempDir,
    /// Проект до намерения: его границы клипов смотрят и после того, как они пропали.
    original: Project,
}

/// Открывает в окне файл тем же путём, что и человек, и ждёт, пока он откроется.
fn open_in(window: &mut Window, file: &Path, expected: &Project) {
    let app = window.app();
    app.save
        .open_at_start(file.to_owned(), &mut app.controller, &mut app.save_events);
    let until = Instant::now() + PATIENCE;
    while window.app().document() != expected {
        assert!(Instant::now() < until, "проект так и не открылся");
        std::thread::sleep(Duration::from_millis(2));
        window.settle();
    }
}

/// В живой программе этот поток заводят при запуске: без него перемена настроек не доходит ни до файла, ни до клиентов.
fn keep_settings(window: &mut Window) {
    window.app().keep_settings().unwrap();
}

/// Предметы у всех четверых ищут и вырезают, камеру изучают, цвет меряют и на кадр смотрят одни и те же подставные, и отвечают они сразу. И помощник кеша тоже.
fn answer_at_once(window: &mut Window) {
    window.app().fake_cache_maker.state().always = Some(Ok(()));
    fake::answer_at_once(&window.app().fake_tracker);
    fake::make_at_once(&window.app().fake_masks);
    fake::steady_at_once(&window.app().fake_steady);
    fake::measure_at_once(&window.app().fake_shots);
    fake::show_a_face(&window.app().fake_faces);
    fake::show_a_thing(&window.app().fake_objects);
}

/// Окну проверок дают видеокарту: чужим программам и наблюдателю оно считает на своей.
fn give_card(window: &mut Window) {
    window.app().card = Some(card());
    // Одалживает её окно само, в ближайшем кадре.
    window.settle();
}

impl Stage {
    pub(super) fn new(way: Way, start: &Start) -> Self {
        let folder = TempDir::new("stand");
        let file = folder.file("intent.fcreator");
        save_document(&start.project, &file, &AtomicProjectWriter::new()).unwrap();
        let loaded = load_document(&file).unwrap();
        let project = loaded.document;
        // Голому ядру говорят, что проект из файла: тогда о вернувшейся к файлу версии оно рассказывает, как остальные.
        let origin = DocumentOrigin::File {
            written_at: loaded.written_at,
            identity: loaded.identity,
        };
        // Полки у каждого свои и на диске: без места шаблон сохранить некуда.
        let shelves = folder.file("shelves");
        let mut author = None;
        let actor = match way {
            Way::Hand => {
                let mut window = Window::with_shelves(ShelvesHome::in_folder(&shelves));
                open_in(&mut window, &file, &project);
                give_card(&mut window);
                keep_settings(&mut window);
                answer_at_once(&mut window);
                saves_only_when_asked(&mut window);
                Actor::Hand(window)
            }
            Way::Program => {
                let mut window = Window::with_shelves(ShelvesHome::in_folder(&shelves));
                open_in(&mut window, &file, &project);
                give_card(&mut window);
                keep_settings(&mut window);
                answer_at_once(&mut window);
                // У службы и голого ядра нейросети уже на месте. Рука скачивает их сама, если они ей нужны.
                for model in ["edgetam", "vitmatte-small-composition-1k"] {
                    window.app().puts_model(model, Presence::Ready);
                }
                let mut bench = Bench::around(window);
                let (connector, secret) = bench.connector("Helper", grants_of_the_stand(&SETS_UP));
                let client = bench.enter(&connector, &secret);
                author = Some(connector);
                Actor::Program(bench, client)
            }
            Way::Service => {
                let headless = Headless::open(&file, &shelves, &SETS_UP);
                let entrance = Entrance::knock(&headless.connector, &headless.secret).unwrap();
                let settings = Settings {
                    answer_within: PATIENCE,
                    ..Settings::named("Helper").unwrap()
                };
                let address = Local::at(headless.address.clone());
                let client = Client::connect(address, entrance, settings).unwrap();
                author = Some(headless.connector.clone());
                Actor::Service(headless, client)
            }
            Way::Kernel => {
                let shelves = ShelvesHome::in_folder(&shelves);
                let opened = Opened {
                    origin,
                    ..Opened::new(project)
                };
                let (host, bare) = bare_kernel(opened, Some(file.clone()), shelves);
                let driver = direct(&host, "driver");
                author = Some("driver".to_owned());
                Actor::Kernel {
                    host,
                    driver,
                    _bare: Box::new(bare),
                }
            }
        };
        let window = match &actor {
            Actor::Hand(window) => Some(window),
            Actor::Program(bench, _) => Some(&bench.window),
            Actor::Service(..) | Actor::Kernel { .. } => None,
        };
        // Запись по часам под нагрузкой попадала между правкой и её отменой, и у руки выходило лишнее «сохранено».
        assert!(
            window.is_none_or(|own| !own.harness.state().save.autosave_enabled()),
            "окно стенда пишет проект само"
        );
        let host = match &actor {
            Actor::Hand(window) => window.harness.state().controller.host().clone(),
            Actor::Program(bench, _) => bench.window.harness.state().controller.host().clone(),
            Actor::Service(headless, _) => headless.host().clone(),
            Actor::Kernel { host, .. } => host.clone(),
        };
        let eye = Eye::new(&host);
        Self {
            actor,
            eye,
            author,
            words: None,
            folder,
            original: start.project.clone(),
        }
    }

    /// Переодевает окно до намерения. У службы и ядра окна нет — им менять нечего.
    pub(super) fn dress(&mut self, look: Look) {
        let window = match &mut self.actor {
            Actor::Hand(window) => window,
            Actor::Program(bench, _) => &mut bench.window,
            Actor::Service(..) | Actor::Kernel { .. } => return,
        };
        match look {
            Look::Usual => {}
            Look::OtherWords => self.words = Some(OtherWords::put_on()),
            Look::NoInspector => {
                let context = window.harness.ctx.clone();
                let hide = WorkspaceAction::TogglePanel(PanelId::Inspector);
                window.app().apply_workspace_action(hide, &context);
            }
        }
        window.settle();
    }

    /// Кто будет просить и с какой версии: спрашивают до намерения.
    pub(super) fn senders(&mut self) -> Senders {
        let base = self.eye.look.revision(VariantId::MAIN);
        let watcher = self.eye.look.parts().1.client();
        let (actor, requests) = match &mut self.actor {
            Actor::Hand(window) => {
                let client = window.app().controller.sign().client;
                // Дела вне документа окно называет само, а правит местным путём без имени — имя такой правке даёт ядро.
                let requests = Requests {
                    prefixes: vec!["window:".to_owned(), "kernel:".to_owned()],
                    after: None,
                };
                (client.expect("окно подписывается собой"), requests)
            }
            Actor::Program(bench, client) => {
                let client: &Client = client;
                let requests = bench.while_it_lives(|| counted(client, base));
                (client.id(), requests)
            }
            Actor::Service(_, client) => (client.id(), counted(client, base)),
            Actor::Kernel { driver, .. } => {
                let requests = Requests {
                    prefixes: vec!["stand-".to_owned()],
                    after: Some(driver.asked()),
                };
                (driver.parts().1.client(), requests)
            }
        };
        Senders {
            actor,
            watcher,
            requests,
            base,
        }
    }

    /// С этого мига события копятся для наблюдателя.
    pub(super) fn listen(&mut self) {
        self.eye.listen();
    }

    /// Исполняет намерение своим способом и отдаёт причину отказа, если он был.
    pub(super) fn perform(&mut self, intent: &Intent, start: &Start) -> Option<String> {
        match &mut self.actor {
            Actor::Hand(window) => {
                window.app().last_refusal = None;
                (intent.hand)(window, start);
                window.settle();
                window.app().last_refusal.take()
            }
            Actor::Program(bench, client) => {
                let client: &Client = client;
                let done = bench.while_it_lives(|| (intent.program)(&mut &*client, start));
                bench.window.settle();
                done.err()
            }
            Actor::Service(_, client) => (intent.program)(&mut &*client, start).err(),
            Actor::Kernel { driver, .. } => (intent.program)(driver, start).err(),
        }
    }

    pub(super) fn window_of_hand(&mut self) -> &mut Window {
        match &mut self.actor {
            Actor::Hand(window) => window,
            _ => panic!("окно есть только у руки"),
        }
    }

    /// Окно, в котором работают рукой или программой.
    pub(super) fn window(&mut self) -> &mut Window {
        match &mut self.actor {
            Actor::Hand(window) => window,
            Actor::Program(bench, _) => &mut bench.window,
            Actor::Service(..) | Actor::Kernel { .. } => panic!("окна у них нет"),
        }
    }

    /// Одна отмена тем же способом, каким делали.
    pub(super) fn undo(&mut self, variant: VariantId) {
        match &mut self.actor {
            Actor::Hand(window) => window.press(Modifiers::CTRL, Key::Z),
            Actor::Program(bench, client) => {
                let mut client: &Client = client;
                bench.while_it_lives(|| Speaker::undo(&mut client, variant));
                bench.window.settle();
            }
            Actor::Service(_, client) => Speaker::undo(&mut &*client, variant),
            Actor::Kernel { driver, .. } => Speaker::undo(driver, variant),
        }
    }

    /// Одна правка словом программы — для проверок самого стенда. Отдаёт причину отказа.
    pub(super) fn ask(&mut self, op: &'static str, input: Value) -> Option<String> {
        let Actor::Kernel { driver, .. } = &mut self.actor else {
            panic!("так просят только голое ядро");
        };
        driver.edit(VariantId::MAIN, &[(op, input)]).err()
    }

    /// Одно действие программы в окне. Отдаёт причину отказа.
    pub(super) fn acts(&mut self, name: &'static str, input: Value) -> Option<String> {
        let Actor::Program(bench, client) = &mut self.actor else {
            panic!("действует программа в окне");
        };
        let client: &Client = client;
        bench
            .while_it_lives(|| (&mut &*client).act(name, input))
            .err()
    }

    pub(super) fn variants(&mut self) -> Vec<protocol::Variant> {
        self.eye.look.variants()
    }

    pub(super) fn shelves(&self) -> Shelved {
        Shelved::read(&self.folder.file("shelves"))
    }

    /// Документ ветки таким, каким он лёг бы в файл.
    pub(super) fn document(&mut self, variant: VariantId) -> Value {
        let (session, link) = self.eye.look.parts();
        let view = session.view_in(link, variant).unwrap();
        self.written(ProjectRecord::of_project(&view.confirmed, None))
    }

    /// Проект целиком, как в файле: главная ветка, остальные и то, от чего каждая выросла. Кто завёл ветку, у руки и у
    /// программы законно разное: своё авторство убирают, чужое остаётся и даёт разницу.
    pub(super) fn whole(&mut self) -> Value {
        let (whole, _) = self.eye.host.work();
        let record = ProjectRecord::of_project(&whole.document, None);
        let mut written = self.written(record.with_variants(&whole.variants));
        let branches = written["variants"]["list"].as_array_mut();
        for branch in branches.into_iter().flatten() {
            let fields = branch.as_object_mut().expect("ветка");
            let made_by = fields.get("made_by").and_then(Value::as_str);
            if made_by == self.author.as_deref() {
                fields.remove("made_by");
            }
        }
        written
    }

    fn written<'a>(&self, record: ProjectRecord<'a>) -> Value {
        let file = self.folder.file("seen.fcreator");
        save_document(record, &file, &AtomicProjectWriter::new()).unwrap();
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap()
    }

    pub(super) fn history(&mut self, variant: VariantId) -> Vec<Value> {
        self.eye.history(variant)
    }

    /// Значения настроек, какими их читает клиент.
    pub(super) fn settings(&mut self) -> Value {
        let mut read = Speaker::read(&mut self.eye.look, "settings.get", json!({}));
        read["values"].take()
    }

    /// Кадрам этого намерения чего-то не хватит, и так задумано.
    pub(super) const fn may_lack(&mut self, names: &'static [&'static str]) {
        self.eye.may_lack = names;
    }

    /// Что на этот вопрос отвечают клиенту.
    pub(super) fn reading(&mut self, query: &str, input: Value) -> Value {
        Speaker::read(&mut self.eye.look, query, input)
    }

    pub(super) fn events(&mut self, awaited: &[&str]) -> Vec<Value> {
        self.eye.events(awaited, QUIET)
    }

    /// То же с другим сроком тишины.
    pub(super) fn events_until_quiet(&mut self, awaited: &[&str], quiet: Duration) -> Vec<Value> {
        self.eye.events(awaited, quiet)
    }

    pub(super) fn host(&self) -> Host {
        self.eye.host.clone()
    }

    /// Кадры ветки точками RGBA.
    pub(super) fn frames(&mut self, variant: VariantId) -> Vec<(String, Media)> {
        let (session, link) = self.eye.look.parts();
        let now = session.view_in(link, variant).unwrap().confirmed;
        let mut frame = |at: String| {
            let input = json!({
                "at": at,
                "within": { "width": FRAME_WIDTH, "height": FRAME_HEIGHT },
            });
            let media = self.eye.resource("project.frame", input, variant);
            (at, media)
        };
        let moments = moments(&self.original, &now);
        moments.into_iter().map(&mut frame).collect()
    }

    /// Звук ветки отсчётами f32.
    pub(super) fn sound(&mut self, variant: VariantId) -> Media {
        let input = json!({ "first_frame": 0, "frames": SOUND_FRAMES });
        self.eye.resource("project.sound", input, variant)
    }
}

/// Пробная правка ничего не меняет, а в ответе — имя операции: по нему видно, как клиент называет свои. Метку можно поставить на
/// любом проекте.
fn counted(client: &Client, revision: Revision) -> Requests {
    let edit = client.edit(Place::root(VariantId::MAIN), revision);
    let mark = json!({ "at": "1s" });
    let receipt = edit.command("marker.add", mark).try_on().unwrap();
    let name = receipt.operation.as_str();
    let (launch, number) = name.rsplit_once('-').expect("клиент считает просьбы");
    Requests {
        prefixes: vec![format!("{launch}-")],
        after: Some(number.parse().unwrap()),
    }
}

/// Моменты кадров: постоянные и по кадру до, на и после каждой границы клипов, прежней и новой. Берут середины кадров:
/// округление не уведёт в соседний.
pub(super) fn moments(before: &Project, now: &Project) -> Vec<String> {
    let frame = now.settings().frame_rate().frame_duration().as_secs_f64();
    let clips = [before, now]
        .into_iter()
        .flat_map(|project| project.tracks())
        .flat_map(|track| track.clips());
    let boundaries = clips.flat_map(|clip| [clip.timeline().start(), clip.timeline().end()]);
    let mut moments: BTreeSet<String> = FRAMES_AT.iter().map(|at| (*at).to_owned()).collect();
    for boundary in boundaries {
        let first = (boundary.as_secs_f64() / frame).round();
        let around = [-0.5, 0.5, 1.5].map(|offset| (first + offset) * frame);
        let inside = around.into_iter().filter(|at| *at >= 0.0);
        moments.extend(inside.map(|at| format!("{at:.4}s")));
    }
    moments.into_iter().collect()
}

/// Ядро без окна и без службы — с теми же исполнителями кадра, звука и действий проекта.
/// Что держит голое ядро живым помимо сессии.
pub(super) struct Bare {
    engine: EnginePorts,
    /// Тот же сторож настроек, что у окна и службы.
    _keeper: SettingsKeeper,
    /// Здесь службы записывают, какие черновики начали.
    _drafts: TempDir,
}

impl Drop for Bare {
    fn drop(&mut self) {
        // Потоки служб кончаются по просьбе, а не сами.
        self.engine.close();
    }
}

/// `file` — где лежит этот проект. `None` — проект из памяти.
fn bare_kernel(opened: Opened, file: Option<PathBuf>, shelves_home: ShelvesHome) -> (Host, Bare) {
    let home = ProjectHome::default();
    if let Some(file) = file {
        let (_, at) = home.read(file).unwrap().split();
        home.begin_at(at);
    }
    bare_kernel_of(opened, home, shelves_home)
}

/// Голое ядро, которое открыло этот файл и само его пишет.
pub(super) fn bare_kernel_at(file: &Path, shelves: &Path) -> (Host, Bare) {
    let home = ProjectHome::default();
    let (opened, at) = home.read(file.to_owned()).unwrap().split();
    home.begin_at(at);
    bare_kernel_of(opened, home, ShelvesHome::in_folder(shelves))
}

/// `home` знает файл проекта: у проекта из памяти его нет.
fn bare_kernel_of(opened: Opened, home: ProjectHome, shelves_home: ShelvesHome) -> (Host, Bare) {
    let lent = Arc::<LentCard>::default();
    let (_, neural) = card();
    let shelves = Shelves::within("/nonexistent");
    let trials = FormatTrials::within("/nonexistent".into(), "test card");
    let window = WindowCard {
        gpu: &gpu(),
        neural: &neural,
        solids: None,
    };
    lent.lend(Some(window), &shelves, &trials);
    let settings = SettingsHome::in_memory();
    let beside = Beside::of(home.clone());
    let asked = home.clone();
    let workshop = as_asked(&settings, &fake::known_models(), lent, move || asked.path());
    let workshop = Arc::new(workshop);
    let runner = HelperProcess::new(Arc::new(|| ()));
    let limits = ClientSettings::default();
    let desk = ExportDesk::alone(Box::new(runner), limits.exports_kept());
    let drafts = TempDir::new("stand-drafts");
    let usual = fake::tools(workshop, &desk);
    let tools = Tools {
        drafts: DraftBook::at(drafts.file("drafts")),
        objects: Objects::new(fake::prompt_objects(), usual.media.cache.gates()),
        models: fake::models_for_masks(),
        ahead: usual.ahead.living_at(beside.clone()),
        ..usual
    };
    // Настройки службам — те же, что меняет стенд, как у окна и настоящей службы.
    let chosen = crate::workspace::chosen_in(&settings);
    let mut engine = EnginePorts::new(tools, chosen, desk, &limits);
    let replaces = Arc::new(ReplacesItself::new(home.clone()));
    let actions = ProjectActions::new(home, replaces.clone());
    let program = ProgramPorts::of(Arc::new(SettingsPort::new(settings.clone())))
        .and(Arc::new(ShelvesPort::new(shelves_home.clone())))
        .and(Arc::new(NoWindow));
    let host = crate::session::start(
        opened,
        &limits,
        Default::default(),
        Arc::new(actions),
        &engine,
        program,
    )
    .unwrap();
    // Службы ядра без рабочих только отказывают.
    engine.start_works(&host).unwrap();
    settings.serve(&host);
    shelves_home.serve(&host);
    replaces.serve(&host);
    beside.serve(&host, &engine.ahead().physics);
    let bare = Bare {
        engine,
        _keeper: SettingsKeeper::start(settings).unwrap(),
        _drafts: drafts,
    };
    (host, bare)
}

/// Голое ядро с пустым проектом: спросить, что оно умеет.
pub(super) fn bare_kernel_of_nothing() -> (Host, Bare) {
    let empty = Opened::new(Project::new(Default::default()));
    bare_kernel(empty, None, ShelvesHome::in_memory())
}

/// Что сохранит окно, если намерение исполнить рукой и нажать «сохранить».
pub(super) fn saved_by_hand(intent: &Intent, start: &Start, from: &[u8]) -> Vec<u8> {
    let folder = TempDir::new("stand-saved");
    let file = folder.file("intent.fcreator");
    std::fs::write(&file, from).unwrap();
    let mut window = Window::new();
    open_in(&mut window, &file, &start.project);
    (intent.hand)(&mut window, start);
    window.settle();
    window.press(Modifiers::CTRL, Key::S);
    let until = Instant::now() + PATIENCE;
    let is_in_flight = |state| matches!(state, SaveState::Saving | SaveState::Dirty);
    while is_in_flight(window.app().controller.save_state()) {
        assert!(Instant::now() < until, "окно не сохранило проект");
        std::thread::sleep(Duration::from_millis(2));
        window.settle();
    }
    assert_eq!(window.app().controller.save_state(), SaveState::Saved);
    std::fs::read(file).unwrap()
}

/// Что станет с проектом после этих операций.
pub(super) fn prepared(project: Project, commands: &[Op]) -> Project {
    let (host, _bare) = bare_kernel(Opened::new(project), None, ShelvesHome::in_memory());
    let mut driver = direct(&host, "setup");
    driver.edit(VariantId::MAIN, commands).unwrap();
    let (session, link) = driver.parts();
    session.view(link).unwrap().confirmed
}

/// Подключение прямо к ядру со всеми правами.
pub(super) fn direct(host: &Host, name: &str) -> Direct {
    let connector = ConnectorId::new(name).unwrap();
    let grants = Right::ALL.iter().map(|right| Grant {
        right: *right,
        decision: Decision::Allow,
        scope: if names_a_place(*right) {
            Scope {
                folders: vec!["/".to_owned()],
                ..Scope::default()
            }
        } else {
            Scope::default()
        },
    });
    host.set_rights(&connector, Rights::read(&DiskFiles, grants.collect()));
    let session = host.session();
    let joined = session.connect(Arrival {
        greeting: Greeting {
            version: protocol::VERSION,
            name: ClientName::new(name).unwrap(),
            resume: None,
            deliveries: vec![Delivery::Raw],
        },
        standing: Standing::Guest(connector),
        kind: ClientKind::Program,
        deliveries: vec![Delivery::Raw],
    });
    Direct::new(session, joined.unwrap().link)
}
