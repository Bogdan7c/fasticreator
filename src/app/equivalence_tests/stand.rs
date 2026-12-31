//! Стенд: четыре исполнителя одного намерения и один наблюдатель на всех. Наблюдатель смотрит на ядро исполнителя теми же
//! просьбами, что и любой клиент, поэтому разница в увиденном — разница в сделанном, а не в способе смотреть.
use super::{speaker::*, start::Start, *};
use crate::editor::SaveState;
use crate::session::works::fake::{self, card};
use crate::widgets::words::OtherWords;
use crate::workspace::{PanelId, WorkspaceAction};
use crate::{
    app::{door_tests::Bench, editing_tests::Window},
    engine::{format_trials::FormatTrials, ports::LentCard, shelves::Shelves},
    export::{ExportDesk, HelperProcess},
    project_file::{AtomicProjectWriter, load_document, save_document},
    serve::Headless,
    session::{
        ClientSettings, EnginePorts, ProgramPorts, project::ProjectActions, window::NoWindow,
    },
    shelves::{ShelvesHome, ShelvesPort},
    test_support::TempDir,
    workspace::{SettingsHome, SettingsKeeper, SettingsPort, as_asked},
};
use client::{Client, Entrance, Local, Settings};
use egui::{Key, Modifiers};
use kernel::{Arrival, DiskFiles, Host, Opened, Rights, Standing};
use media_engine::test_support::gpu;
use model_store::Presence;
use protocol::{
    ClientKind, ClientName, ConnectorId, Decision, Delivery, EventBody, Grant, Greeting, Place,
    Request, ResourceId, Right, Scope, ServerMessage, Subscribe, Topic,
};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

/// Дольше этого здесь ничего не ждут.
pub(super) const PATIENCE: Duration = Duration::from_secs(60);

/// Столько ждут новости, которую рассказывает чужой поток.
const NEWS_PATIENCE: Duration = Duration::from_secs(10);
/// Кадр берут в этот момент и такого размера: маленький считается быстро, а надпись и фигура на нём видны.
const FRAME_AT: &str = "1s";
const FRAME_WIDTH: u32 = 320;
const FRAME_HEIGHT: u32 = 180;
/// Кусок звука: десятая секунды с половины секунды от начала.
const SOUND_FROM: i64 = 24_000;
const SOUND_FRAMES: u32 = 4_800;

/// Права сверх правки монтажа: часть намерений меняет настройки и полки.
pub(super) const SETS_UP: [Right; 2] = [Right::ChangeSettings, Right::ChangeShelves];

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
    /// Пока стенд жив, подписи подменены, если он так одет.
    words: Option<OtherWords>,
    /// Свои файлы исполнителя: проект, который он открыл, и снимки документа наблюдателя.
    folder: TempDir,
}

/// Открывает в окне файл тем же путём, что и человек, и ждёт, пока он откроется.
fn open_in(window: &mut Window, file: &Path, expected: &Project) {
    let app = window.app();
    app.save
        .open_file(file.to_owned(), &app.controller, &mut app.save_events);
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

/// Предметы у всех четверых ищут и вырезают одни и те же подставные, и отвечают они сразу.
fn answer_searches(window: &mut Window) {
    fake::answer_at_once(&window.app().fake_tracker);
    fake::make_at_once(&window.app().fake_masks);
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
        let project = load_document(&file).unwrap().document;
        // Полки у каждого свои и на диске: без места шаблон сохранить некуда.
        let shelves = folder.file("shelves");
        let actor = match way {
            Way::Hand => {
                let mut window = Window::with_shelves(ShelvesHome::in_folder(&shelves));
                open_in(&mut window, &file, &project);
                give_card(&mut window);
                keep_settings(&mut window);
                answer_searches(&mut window);
                Actor::Hand(window)
            }
            Way::Program => {
                let mut window = Window::with_shelves(ShelvesHome::in_folder(&shelves));
                open_in(&mut window, &file, &project);
                give_card(&mut window);
                keep_settings(&mut window);
                answer_searches(&mut window);
                // У службы и голого ядра нейросети уже на месте. Рука скачивает их сама, если они ей нужны.
                for model in ["edgetam", "vitmatte-small-composition-1k"] {
                    window.app().puts_model(model, Presence::Ready);
                }
                let mut bench = Bench::around(window);
                let (client, _) = bench.helper_with(SETS_UP);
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
                Actor::Service(headless, client)
            }
            Way::Kernel => {
                let shelves = ShelvesHome::in_folder(&shelves);
                let (host, bare) = bare_kernel(project, shelves);
                let driver = direct(&host, "driver");
                Actor::Kernel {
                    host,
                    driver,
                    _bare: Box::new(bare),
                }
            }
        };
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
            words: None,
            folder,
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

    pub(super) fn variants(&mut self) -> Vec<protocol::Variant> {
        self.eye.look.variants()
    }

    /// Документ ветки таким, каким он лёг бы в файл.
    pub(super) fn document(&mut self, variant: VariantId) -> Value {
        let view = self.eye.session.view_in(self.eye.link, variant).unwrap();
        let file = self.folder.file("seen.fcreator");
        save_document(&view.confirmed, &file, &AtomicProjectWriter::new()).unwrap();
        let bytes = std::fs::read(&file).unwrap();
        let mut document: Value = serde_json::from_slice(&bytes).unwrap();
        // Ключ шаблона — новая случайная личность при каждом сохранении на полку: сравнивают, что она есть, а не какая.
        let compounds = document["project"]["compounds"].as_array_mut();
        for compound in compounds.into_iter().flatten() {
            if let Some(key) = compound.pointer_mut("/template/key") {
                *key = json!("новый ключ");
            }
        }
        document
    }

    /// Записи истории ветки от свежей к старой: название и стоит ли она в документе. Версии и номера клиентов у каждого
    /// исполнителя свои — их не сравнивают.
    pub(super) fn history(&mut self, variant: VariantId) -> Vec<(Option<String>, bool)> {
        let items = self.eye.look.page(variant, "history.list", json!({}));
        let past: Vec<protocol::PastEdit> = serde_json::from_value(items).unwrap();
        let entry = |edit: protocol::PastEdit| (edit.label, edit.is_standing);
        past.into_iter().map(entry).collect()
    }

    /// Значения настроек, какими их читает клиент.
    pub(super) fn settings(&mut self) -> Value {
        let mut read = Speaker::read(&mut self.eye.look, "settings.get", json!({}));
        read["values"].take()
    }

    /// Что на этот вопрос отвечают клиенту.
    pub(super) fn reading(&mut self, query: &str, input: Value) -> Value {
        Speaker::read(&mut self.eye.look, query, input)
    }

    pub(super) fn events(&mut self, expects_settings: bool) -> Vec<Value> {
        self.eye.events(expects_settings)
    }

    /// Кадр ветки точками RGBA.
    pub(super) fn frame(&mut self, variant: VariantId) -> Vec<u8> {
        let input = json!({
            "at": FRAME_AT,
            "within": { "width": FRAME_WIDTH, "height": FRAME_HEIGHT },
        });
        self.eye.resource("project.frame", input, variant)
    }

    /// Кусок звука ветки отсчётами f32.
    pub(super) fn sound(&mut self, variant: VariantId) -> Vec<u8> {
        let input = json!({ "first_frame": SOUND_FROM, "frames": SOUND_FRAMES });
        self.eye.resource("project.sound", input, variant)
    }
}

/// Ядро без окна и без службы — с теми же исполнителями кадра, звука и действий проекта.
/// Что держит голое ядро живым помимо сессии.
pub(super) struct Bare {
    engine: EnginePorts,
    /// Тот же сторож настроек, что у окна и службы.
    _keeper: SettingsKeeper,
}

impl Drop for Bare {
    fn drop(&mut self) {
        // Потоки служб кончаются по просьбе, а не сами.
        self.engine.close();
    }
}

fn bare_kernel(project: Project, shelves_home: ShelvesHome) -> (Host, Bare) {
    let lent = Arc::<LentCard>::default();
    let (_, neural) = card();
    let shelves = Shelves::within("/nonexistent");
    let trials = FormatTrials::within("/nonexistent".into(), "test card");
    lent.lend(Some((&gpu(), &neural)), &shelves, &trials);
    let settings = SettingsHome::in_memory();
    let workshop = Arc::new(as_asked(&settings, &fake::known_models(), lent));
    let runner = HelperProcess::new(Arc::new(|| ()));
    let limits = ClientSettings::default();
    let desk = ExportDesk::new(Box::new(runner), limits.exports_kept());
    let mut tools = fake::tools(workshop, &desk);
    tools.objects = fake::prompt_objects();
    tools.models = fake::models_for_masks();
    // Настройки службам — те же, что меняет стенд, как у окна и настоящей службы.
    let chosen = crate::workspace::chosen_in(&settings);
    let mut engine = EnginePorts::new(tools, chosen, desk, &limits);
    let actions = ProjectActions::new(
        Default::default(),
        Arc::<crate::session::project::Errands>::default(),
    );
    let program = ProgramPorts::of(Arc::new(SettingsPort::new(settings.clone())))
        .and(Arc::new(ShelvesPort::new(shelves_home.clone())))
        .and(Arc::new(NoWindow));
    let host = crate::session::start(
        Opened::new(project),
        &limits,
        Default::default(),
        Arc::new(actions),
        &engine,
        program,
    )
    .unwrap();
    engine.start_works(&host).unwrap();
    settings.serve(&host);
    shelves_home.serve(&host);
    let bare = Bare {
        engine,
        _keeper: SettingsKeeper::start(settings).unwrap(),
    };
    (host, bare)
}

/// Голое ядро с пустым проектом: спросить, что оно умеет.
pub(super) fn bare_kernel_of_nothing() -> (Host, Bare) {
    bare_kernel(Project::new(Default::default()), ShelvesHome::in_memory())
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
    let (host, _bare) = bare_kernel(project, ShelvesHome::in_memory());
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
        scope: Scope::default(),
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

/// Наблюдатель: только читает.
struct Eye {
    look: Direct,
    session: kernel::Session,
    link: kernel::Link,
}

impl Eye {
    fn new(host: &Host) -> Self {
        let look = direct(host, "eye");
        let (session, link) = look.parts();
        Self {
            look,
            session,
            link,
        }
    }

    fn listen(&mut self) {
        let subscribe = Subscribe {
            topics: vec![Topic::Document, Topic::Settings],
            after: None,
        };
        self.look.ask(Request::Subscribe(subscribe)).unwrap();
    }

    /// События без того, что у каждого прогона своё: номеров версий, клиентов, операций и личности проекта.
    ///
    /// Если настройки стали другими, ждёт новость о них: не пришла за срок — это разница с рукой, а не повод мигать.
    fn events(&mut self, expects_settings: bool) -> Vec<Value> {
        let until = Instant::now() + NEWS_PATIENCE;
        let mut bodies = Vec::new();
        loop {
            let batch = self.session.read_events(self.link, usize::MAX).unwrap();
            assert!(
                batch.gap.is_none(),
                "часть событий пропала: {:?}",
                batch.gap
            );
            let fresh = batch.events.iter().map(|event| event.body.clone());
            bodies.extend(fresh.map(without_run_numbers));
            let is_told = bodies
                .iter()
                .any(|body| body["event"] == "settings_changed");
            if !expects_settings || is_told || Instant::now() > until {
                return bodies;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn resource(&mut self, resource: &str, input: Value, variant: VariantId) -> Vec<u8> {
        let request = Request::Acquire {
            resource: resource.to_owned(),
            input,
            place: Place::root(variant),
        };
        let lease = match self.look.ask(request) {
            Ok(ServerMessage::Lease { lease, .. }) => lease,
            other => panic!("ждали {resource}: {other:?}"),
        };
        assert!(!lease.is_draft, "{lease:?}");
        let bytes = self.fetch(lease.id);
        let released = self.look.ask(Request::Release { resource: lease.id });
        released.unwrap();
        bytes
    }

    fn fetch(&mut self, resource: ResourceId) -> Vec<u8> {
        let mut bytes = Vec::new();
        loop {
            let offset = bytes.len() as u64;
            let request = Request::Fetch { resource, offset };
            let (piece, total) = match self.look.ask(request) {
                Ok(ServerMessage::Piece {
                    bytes: piece,
                    total,
                    ..
                }) => (piece, total),
                other => panic!("ждали куска: {other:?}"),
            };
            bytes.extend_from_slice(&piece);
            if bytes.len() as u64 >= total {
                return bytes;
            }
        }
    }
}

/// Поля, в которых у двух одинаковых прогонов законно разные числа.
const RUN_NUMBERS: [&str; 4] = ["revision", "project", "undone", "of"];

fn without_run_numbers(body: EventBody) -> Value {
    let mut told = serde_json::to_value(body).unwrap();
    let fields = told.as_object_mut().unwrap();
    for name in RUN_NUMBERS {
        fields.remove(name);
    }
    told
}
