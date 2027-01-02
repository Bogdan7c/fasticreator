//! Чужая программа и живое окно: каналы включаются настройками, проект меняется по просьбе снаружи тем же путём, что и по
//! просьбе человека, а сделанное рядом не пропадает ни при закрытии, ни при открытии другого проекта.
mod meanwhile;
mod never_stops;
mod rights_lives;
mod rights_matrix;
mod rights_table;
mod rights_window;
mod settings;
mod shelves;
mod undoing;
mod works;

use super::{EditorApp, close::CloseState, editing_tests::Window, picker::FilePicker};
use crate::preferences::touched::Touched;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::time::Time,
    project_file::AtomicProjectWriter,
    session::door::{Access, DoorAction, DoorAnswer, DoorSettings, GateView, Level, Profile, What},
    session::project::{PendingIntent, SaveEvent, UnsavedChoice},
    state::settings_window::SettingsPage,
    test_support::TempDir,
    ui::{
        confirm::UnsavedAnswer,
        connections::{ConnectionsAction, words},
    },
    workspace::WorkspaceAction,
};
use client::{
    Client, Entrance, Error, Local, News, Settings,
    protocol::{EventBody, Place, Receipt, Topic, VariantId},
};
use egui_kittest::kittest::Queryable as _;
use kernel::{Arrival, DiskFiles, Host, Link, Rights, Standing, reasons};
use protocol::{
    CapabilityKind, ClientKind, ClientName, ConnectorId, Decision, Delivery, Grant, Greeting,
    RefusalCode, Right, Scope, ServerMessage, ShelfName,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);
/// Плашка, на которой программа просит о правке.
const CHANGES: &str = "Helper wants to change your variant “Main”";

pub(super) struct Bench {
    folder: TempDir,
    pub(super) window: Window,
    /// Чем входит последняя заведённая программа: соединений у неё бывает и несколько.
    last_secret: Option<(String, String)>,
}

/// Окно пишет проект, только когда велят. Иначе проверку решало бы, успело ли сработать автосохранение.
pub(super) fn saves_only_when_asked(window: &mut Window) {
    let app = window.app();
    if app.save.autosave_enabled() {
        app.apply_file_choice(crate::ui::file_menu::FileMenuChoice::ToggleAutosave);
    }
}

impl Bench {
    fn new() -> Self {
        Self::around(Window::new())
    }

    /// Ждёт вопроса о закрытии. Спрашивают, когда диск ответил, что лежит в файле проекта.
    fn waits_for_the_question(&mut self) {
        self.window.wait_until("вопроса о правке", |window| {
            window.app().save.question() == Some(PendingIntent::CloseWindow)
        });
    }

    /// Дверь открывается в уже готовом окне.
    pub(super) fn around(window: Window) -> Self {
        let mut bench = Self {
            folder: TempDir::new("door-window"),
            window,
            last_secret: None,
        };
        let settings = DoorSettings {
            local: true,
            folder: Some(bench.folder.file("run")),
            ..DoorSettings::default()
        };
        saves_only_when_asked(&mut bench.window);
        bench.set(settings);
        bench
    }

    /// Правка настроек, какой её пришлёт панель.
    fn set(&mut self, settings: DoorSettings) {
        let context = self.window.harness.ctx.clone();
        let shown = self.window.app().workspace.settings().door.clone();
        let Some(touched) = Touched::between(shown, settings) else {
            return;
        };
        let change = WorkspaceAction::SetDoor(Box::new(touched));
        self.window.app().apply_workspace_action(change, &context);
        self.window.settle();
    }

    /// Чужая программа, которой можно править и трогать файлы одной папки.
    pub(super) fn helper(&mut self) -> Client {
        self.helper_with([]).0
    }

    /// Та же программа, но с этими правами сверх обычных, и имя её коннектора.
    pub(super) fn helper_with(
        &mut self,
        more: impl IntoIterator<Item = Right>,
    ) -> (Client, ConnectorId) {
        let access = Access {
            folders: vec![self.folder.path().display().to_string()],
            ..Access::usual(Level::Edit)
        };
        let (connector, secret) = self.connector("Helper", access.grants_with(more));
        let client = self.enter(&connector, &secret);
        self.last_secret = Some((connector.clone(), secret));
        (client, ConnectorId::new(connector).unwrap())
    }

    /// Ещё одно соединение последней такой программы.
    pub(super) fn same_helper(&mut self) -> Client {
        let (connector, secret) = self.last_secret.clone().expect("программы ещё нет");
        self.enter(&connector, &secret)
    }

    /// Такая же программа, но трогать файлы ей можно в этой папке.
    pub(super) fn helper_in(&mut self, folder: &Path) -> Client {
        let access = Access {
            folders: vec![folder.display().to_string()],
            ..Access::usual(Level::Edit)
        };
        self.guest("Helper", access.grants_with([]))
    }

    /// Программа с этим именем и этими правами.
    pub(super) fn guest(&mut self, name: &str, grants: Vec<Grant>) -> Client {
        let (connector, secret) = self.connector(name, grants);
        self.enter(&connector, &secret)
    }

    /// Программа входит через уже заведённый коннектор.
    pub(super) fn enter(&mut self, connector: &str, secret: &str) -> Client {
        self.enter_as("Helper", connector, secret)
    }

    /// То же под этим именем: им программа называет себя сама.
    pub(super) fn enter_as(&mut self, name: &str, connector: &str, secret: &str) -> Client {
        let entrance = Entrance::knock(connector, secret).unwrap();
        let settings = Settings {
            answer_within: PATIENCE,
            reconnect_for: PATIENCE,
            // «Занято» хотят увидеть сразу, а не после повторов.
            retry_for: Duration::ZERO,
            ..Settings::named(name).unwrap()
        };
        Client::connect(Local::at(self.address()), entrance, settings).unwrap()
    }

    /// Заводит коннектор с этими правами. Отдаёт его имя у двери и секрет.
    pub(super) fn connector(&mut self, name: &str, grants: Vec<Grant>) -> (String, String) {
        let app = self.window.app();
        let name = name.to_owned();
        let profile = Profile::LocalProgram;
        let added = app.door.carry_out(DoorAction::Add { name, profile });
        let Ok(DoorAnswer::Secret { connector, secret }) = added else {
            panic!("коннектор не заведён: {added:?}");
        };
        app.door
            .carry_out(DoorAction::SetGrants {
                connector: connector.clone(),
                grants,
            })
            .unwrap();
        (connector.as_str().to_owned(), secret.reveal().to_owned())
    }

    /// Где живое окно ждёт программ этого компьютера.
    pub(super) fn address(&mut self) -> String {
        match self.window.app().door_view().local {
            GateView::Open(path) => path,
            closed => panic!("дверь закрыта: {closed:?}"),
        }
    }

    /// Просьба снаружи, пока окно живёт своей жизнью и рисует кадр за кадром.
    pub(super) fn act(
        &mut self,
        client: &Client,
        action: &str,
        input: Value,
    ) -> Result<Value, Error> {
        self.while_it_lives(|| client.act(action, input))
    }

    /// Что бы программа ни просила, окно тем временем живёт своей жизнью и рисует кадр за кадром.
    pub(super) fn while_it_lives<T: Send>(&mut self, ask: impl FnOnce() -> T + Send) -> T {
        /// Кадр ожидания двигает время окна не больше, чем проспали на самом деле. Обычный шаг проверки — четверть секунды, и
        /// на занятой машине, пока ждали ответа, показ доигрывал монтаж до конца.
        const NAP: Duration = Duration::from_millis(1);
        let window = &mut self.window;
        std::thread::scope(|scope| {
            let asking = scope.spawn(ask);
            let until = Instant::now() + PATIENCE;
            while !asking.is_finished() {
                assert!(Instant::now() < until, "просьба так и не исполнилась");
                let now = window.harness.ctx.input(|input| input.time);
                window.harness.input_mut().time = Some(now + NAP.as_secs_f64());
                window.app().fake_playback().is_measured_now();
                window.harness.step();
                std::thread::sleep(NAP);
            }
            // Дальше время снова идёт обычным шагом.
            window.harness.input_mut().time = None;
            asking.join().unwrap()
        })
    }

    /// Программа просит поставить метку и ждёт, а человек, увидев плашку, нажимает на ней `answer`.
    fn asks(&mut self, client: &Client, at: &str, answer: &str) -> Result<Receipt, Error> {
        self.answers(CHANGES, answer, || mark(client, at))
    }

    /// Программа просит о чём-то и ждёт, а человек, увидев плашку `card`, нажимает на ней `answer`.
    pub(super) fn answers<T: Send>(
        &mut self,
        card: &str,
        answer: &str,
        ask: impl FnOnce() -> T + Send,
    ) -> T {
        let window = &mut self.window;
        let answered = std::thread::scope(|scope| {
            let asking = scope.spawn(ask);
            let until = Instant::now() + PATIENCE;
            while window.harness.query_by_label(card).is_none() {
                assert!(Instant::now() < until, "плашки так и нет");
                window.harness.step();
                std::thread::sleep(Duration::from_millis(1));
            }
            // Первый кадр плашка примеряется к месту: нажимают, когда она встала.
            window.settle();
            press(window, answer);
            assert!(window.harness.query_by_label(card).is_none());
            while !asking.is_finished() {
                assert!(Instant::now() < until, "ответа так и нет");
                window.harness.step();
                std::thread::sleep(Duration::from_millis(1));
            }
            asking.join().unwrap()
        });
        self.window.settle();
        answered
    }

    fn saves_as(&mut self, client: &Client, name: &str) -> PathBuf {
        let path = self.folder.file(name);
        self.act(client, "project.save_as", json!({ "path": path }))
            .unwrap();
        self.window.settle();
        path
    }

    fn markers(&mut self) -> usize {
        self.window.app().document().markers().len()
    }
}

fn mark(client: &Client, at: &str) -> Result<Receipt, Error> {
    let revision = client.situation()?.revision;
    let edit = client.edit(Place::root(VariantId(1)), revision);
    edit.command("marker.add", json!({ "at": at })).send()
}

/// Дверь открывает и закрывает правка настроек, без перезапуска, а панель видит, кто вошёл и что сделал.
#[test]
fn the_settings_open_and_close_the_door_of_a_live_window() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    let before = bench.markers();
    mark(&helper, "1.5s").unwrap();
    bench.window.settle();
    assert_eq!(bench.markers(), before + 1, "чужая правка на экране");
    let view = bench.window.app().door_view();
    assert_eq!(view.connectors[0].clients.len(), 1);
    let until = Instant::now() + PATIENCE;
    let deed = loop {
        let mut connectors = bench.window.app().door_view().connectors;
        if let Some(deed) = connectors.remove(0).last_deed {
            break deed.what;
        }
        assert!(Instant::now() < until, "правка не видна панели");
        std::thread::sleep(Duration::from_millis(2));
    };
    assert!(matches!(deed, What::Edited { .. }), "{deed:?}");
    bench.set(DoorSettings::default());
    assert_eq!(bench.window.app().door_view().local, GateView::Off);
}

/// Сохранила чужая программа — и окно знает новый файл: шапка, автосохранение и Ctrl+S идут туда же.
#[test]
fn a_file_chosen_by_a_program_is_the_file_of_the_window() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    let path = bench.saves_as(&helper, "From outside.fcreator");
    let app = bench.window.app();
    assert_eq!(app.save.location(), Some(&*path));
    assert_eq!(app.state.project_name, "From outside");
    let before = std::fs::read(&path).unwrap();
    mark(&helper, "2s").unwrap();
    bench.window.settle();
    bench.window.press(egui::Modifiers::CTRL, egui::Key::S);
    let until = Instant::now() + PATIENCE;
    while std::fs::read(&path).unwrap() == before {
        assert!(Instant::now() < until, "Ctrl+S не записал в этот файл");
        bench.window.harness.step();
    }
}

/// Файл изменила третья программа. Гость и окно слышат об этом одно и то же: гость — причину с именем из словаря, событие и
/// обстановку, человек — вопрос. Чужая работа цела, пока кто-то из них прямо не скажет её заменить.
#[test]
fn a_guest_and_the_window_hear_the_same_about_a_foreign_change() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    let path = bench.saves_as(&helper, "Film.fcreator");
    helper.subscribe(&[Topic::Document]).unwrap();
    let marks = bench.markers();
    mark(&helper, "1s").unwrap();
    std::fs::write(&path, "someone's work").unwrap();
    let refused = bench.act(&helper, "project.save", json!({})).unwrap_err();
    assert_eq!(refused.reason(), Some(reasons::FILE_CHANGED_OUTSIDE));
    assert_eq!(refused.refusal().unwrap().code, RefusalCode::Conflict);
    let told = loop {
        match helper.next_news(PATIENCE).unwrap() {
            Some(News::Event(event)) => {
                if let EventBody::FileTrouble { reason, .. } = event.body {
                    break reason;
                }
            }
            other => panic!("ждали события: {other:?}"),
        }
    };
    assert_eq!(told.as_deref(), Some(reasons::FILE_CHANGED_OUTSIDE));
    let trouble = helper.situation().unwrap().file_trouble;
    assert_eq!(trouble.as_deref(), Some(reasons::FILE_CHANGED_OUTSIDE));

    bench.window.settle();
    bench.window.press(egui::Modifiers::CTRL, egui::Key::S);
    let title = crate::ui::notices::CHANGED_OUTSIDE_TITLE;
    let until = Instant::now() + PATIENCE;
    while bench.window.harness.query_by_label(title).is_none() {
        assert!(Instant::now() < until, "вопроса так и нет");
        bench.window.harness.step();
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"someone's work");
    // Пока человек решает, чужая просьба открыть другой проект ждать не заставит.
    let discard = json!({ "unsaved": "discard", "work": helper.situation().unwrap().work });
    let busy = bench.act(&helper, "project.new", discard);
    assert_eq!(busy.unwrap_err().reason(), Some(reasons::WINDOW_BUSY));
    let replace = json!({ "path": path, "if_exists": "replace" });
    bench.act(&helper, "project.save_as", replace).unwrap();
    bench.window.settle();
    assert_eq!(bench.markers(), marks + 1);
    let saved = crate::project_file::load_document(&path).unwrap().document;
    assert_eq!(saved.markers().len(), marks + 1);
    assert_eq!(helper.situation().unwrap().file_trouble, None);
    let title = bench.window.harness.query_by_label(title);
    assert!(title.is_none(), "спрашивать больше не о чем");
}

/// Другой проект окно открывает по просьбе снаружи само: документ, имя и файл меняются вместе.
#[test]
fn a_program_opens_another_project_in_the_window() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    let film = bench.saves_as(&helper, "Film.fcreator");
    let marks = bench.markers();
    // Работа, которой нет в файле, сама не пропадёт.
    mark(&helper, "1s").unwrap();
    let refused = bench.act(&helper, "project.new", json!({})).unwrap_err();
    assert_eq!(refused.reason(), Some("project.unsaved"));
    let discard = json!({ "unsaved": "discard", "work": helper.situation().unwrap().work });
    bench.act(&helper, "project.new", discard).unwrap();
    assert_eq!(bench.markers(), 0);
    assert_eq!(bench.window.app().document().media_sources(), []);
    assert_eq!(bench.window.app().save.location(), None);
    let open = json!({ "path": film });
    bench.act(&helper, "project.open", open.clone()).unwrap();
    assert_eq!(bench.markers(), marks);
    let app = bench.window.app();
    assert_eq!(app.save.location(), Some(&*film));
    assert_eq!(app.state.project_name, "Film");

    // Человек выбирает настройки проекта: чужая просьба его не обрывает.
    app.open_project_settings();
    let refused = bench.act(&helper, "project.open", open).unwrap_err();
    assert_eq!(refused.reason(), Some("window.busy"));
}

/// Человек закрывает сохранённый проект. Чужой программе с этого мига велят подождать, а правка, которую он успел сделать сам, молча не
/// пропадает: о ней спрашивают, и пока он думает, программа правит дальше.
#[test]
fn closing_the_window_never_loses_a_late_edit_from_outside() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    bench.saves_as(&helper, "Film.fcreator");
    let app = bench.window.app();
    app.request_close();
    assert_eq!(app.close, CloseState::Open);
    let refused = mark(&helper, "1s").unwrap_err();
    assert_eq!(refused.reason(), Some(reasons::WINDOW_BUSY));
    mark_by_hand(app, 1.0);
    bench.waits_for_the_question();
    let app = bench.window.app();
    assert_eq!(app.close, CloseState::Open);
    // Передумал закрывать — дверь снова открыта, и программа вернулась на своё место сама.
    answer(app, UnsavedChoice::Cancel);
    bench.window.settle();
    mark(&helper, "2s").unwrap();
    bench.window.settle();
    bench.window.app().request_close();
    bench.window.harness.step();
    mark(&helper, "3s").unwrap();
    answer(bench.window.app(), UnsavedChoice::Cancel);
    bench.window.settle();
    bench.window.settle();
    // Увидел и эту правку, согласился потерять — окно закрывается, и править больше некому.
    let app = bench.window.app();
    app.request_close();
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    let refused = mark(&helper, "4s").unwrap_err();
    assert_eq!(refused.reason(), Some(reasons::WINDOW_BUSY));
    bench.window.harness.step();
    assert_eq!(bench.window.app().close, CloseState::Complete);
    assert_eq!(bench.window.app().door_view().local, GateView::Off);
}

/// Кадры чужой программе рисует видеокарта окна. Человек передумал закрываться — рисует и дальше.
#[test]
fn the_card_of_the_window_serves_programs_until_it_is_really_closed() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    bench.saves_as(&helper, "Film.fcreator");
    let frame = || {
        let room = json!({ "width": 64, "height": 64 });
        let input = json!({ "at": "0s", "within": room });
        helper.picture(input, Place::root(VariantId(1)))
    };
    let refused = frame().unwrap_err();
    assert_eq!(refused.reason(), Some("engine.not_available_here"));
    bench.window.app().card = Some(crate::session::works::fake::card());
    bench.window.settle();
    assert_eq!(frame().unwrap().width, 64);

    bench.window.app().request_close();
    mark_by_hand(bench.window.app(), 1.0);
    bench.waits_for_the_question();
    let app = bench.window.app();
    answer(app, UnsavedChoice::Cancel);
    bench.window.settle();
    assert_eq!(frame().unwrap().width, 64);
}

/// Куда ядро пишет программе, которая перестала читать. Держит дверь занятой, пока его не отпустят.
#[derive(Clone, Default)]
struct Stuck(Arc<(Mutex<StuckState>, Condvar)>);

#[derive(Default)]
struct StuckState {
    is_reached: bool,
    is_free: bool,
}

impl Stuck {
    fn change(&self, how: impl FnOnce(&mut StuckState)) {
        how(&mut self.0.0.lock().unwrap());
        self.0.1.notify_all();
    }

    fn wait(&self, ready: impl Fn(&StuckState) -> bool) {
        let state = self.0.0.lock().unwrap();
        let waited = self
            .0
            .1
            .wait_timeout_while(state, PATIENCE, |state| !ready(state));
        assert!(!waited.unwrap().1.timed_out(), "застрявшего не дождались");
    }
}

impl std::io::Write for Stuck {
    fn write(&mut self, from: &[u8]) -> std::io::Result<usize> {
        self.change(|state| state.is_reached = true);
        self.wait(|state| state.is_free);
        Ok(from.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Программа внутри редактора: в дверь она не ходит и кадр получает видеопамятью.
fn panel(host: &Host) -> Link {
    let connector = ConnectorId::new("panel").unwrap();
    let grant = Grant {
        right: Right::ReadFrames,
        decision: Decision::Allow,
        scope: Scope::default(),
    };
    let rights = Rights::read(&DiskFiles, vec![grant]);
    host.load_rights(&connector, rights).unwrap();
    let joined = host.session().connect(Arrival {
        greeting: Greeting {
            version: protocol::VERSION,
            name: ClientName::new("Panel").unwrap(),
            resume: None,
            deliveries: vec![Delivery::Shared],
        },
        standing: Standing::Guest(connector),
        kind: ClientKind::Program,
        deliveries: vec![Delivery::Shared],
    });
    joined.unwrap().link
}

/// Окно закрывают, а дверь ещё ждёт программу, которая не дочитала ответ. Кадры остальным в это время не начинают: отказ приходит
/// сразу, а не когда дверь дождётся.
#[test]
fn a_closing_window_refuses_frames_before_it_waits_for_programs() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    bench.saves_as(&helper, "Film.fcreator");
    bench.window.app().card = Some(crate::session::works::fake::card());
    bench.window.settle();
    let app = bench.window.app();
    let host = app.controller.host().clone();
    let door = app.door.door_for_streams().unwrap();
    let (stuck, (from, mut asks)) = (Stuck::default(), std::io::pipe().unwrap());
    let launcher = ConnectorId::new("launcher").unwrap();
    let to = stuck.clone();
    let talk = std::thread::spawn(move || door.converse(from, to, launcher));
    let hello = json!({ "type": "hello", "version": protocol::VERSION, "name": "Launcher" });
    writeln!(asks, "{hello}").unwrap();
    stuck.wait(|state| state.is_reached);

    // Её просьбы дверь не остановит: остановить их может только окно.
    let panel = panel(&host);
    let frame = move || {
        let ask = protocol::Request::Acquire {
            resource: "project.frame".to_owned(),
            input: json!({ "at": "0s", "within": { "width": 64, "height": 64 } }),
            place: Place::root(VariantId(1)),
        };
        let session = host.session();
        let answer = session.handle(panel, protocol::RequestId(1), ask);
        match answer {
            ServerMessage::Lease { lease, .. } => {
                let resource = lease.id;
                session.handle(
                    panel,
                    protocol::RequestId(2),
                    protocol::Request::Release { resource },
                );
                None
            }
            ServerMessage::Refused { refusal, .. } => refusal.reason.map(String::from),
            other => panic!("ждали кадра: {other:?}"),
        }
    };
    assert_eq!(frame(), None, "до закрытия кадры рисуют");
    let freeing = std::thread::spawn(move || {
        let until = Instant::now() + PATIENCE;
        while frame().as_deref() != Some(kernel::reasons::ENGINE_CLOSING) {
            assert!(Instant::now() < until, "кадры рисуют и дальше");
        }
        stuck.change(|state| state.is_free = true);
    });
    app.request_close();
    let began = Instant::now();
    // Сперва заглянут в файл проекта, лежит ли работа в нём, а потом закроют.
    while bench.window.app().close != CloseState::Complete {
        assert!(began.elapsed() < PATIENCE, "окно не закрывается");
        bench.window.harness.step();
    }
    let took = began.elapsed();
    // Дверь ждала бы застрявшего пять секунд; отпускает его только отказ в кадре.
    assert!(
        took < Duration::from_secs(4),
        "сначала ждали дверь: {took:?}"
    );
    freeing.join().unwrap();
    talk.join().unwrap().unwrap();
}

/// Правка самого человека.
fn mark_by_hand(app: &mut EditorApp, at: f64) {
    let at = Time::try_from_secs_f64(at).unwrap();
    app.apply_actions(vec![EditorAction::Command(EditorCommand::AddMarker { at })]);
}

fn answer(app: &mut EditorApp, choice: UnsavedChoice) {
    let name = app.state.project_name.clone();
    let (controller, events) = (&mut app.controller, &mut app.save_events);
    app.save.answer_unsaved(choice, &name, controller, events);
}

/// Файл уже выбран и прочитан, но кадр, который откроет его, ещё не наступил. Чужой программе велят подождать, а правка, которая всё же
/// вышла в этот миг, цела: последнее слово — за замком ядра, а не за тем, что окно видело раньше.
#[test]
fn an_edit_confirmed_just_before_the_replacement_is_not_lost() {
    for intent in [PendingIntent::OpenProject, PendingIntent::NewProject] {
        let mut bench = Bench::new();
        let helper = bench.helper();
        let film = bench.saves_as(&helper, "Film.fcreator");
        let picker = SlowPicker {
            chosen: Some(film),
            meanwhile: Arc::default(),
        };
        let app = bench.window.app();
        app.attach_save_flow(Box::new(AtomicProjectWriter::new()), Box::new(picker));
        let (controller, events) = (&mut app.controller, &mut app.save_events);
        match intent {
            PendingIntent::OpenProject => app.save.request_open(controller, events),
            _ => app.save.request_new(controller, events),
        }
        // Файл уже прочитан, и замена решена, но окно её ещё не исполнило. Первое же событие — не она: новый стол сперва говорит, где проект лежит.
        let is_decided = |event: &SaveEvent| {
            matches!(
                event,
                SaveEvent::ProjectOpened { .. } | SaveEvent::ProjectCreated { .. }
            )
        };
        while !app.save_events.iter().any(is_decided) {
            app.save.pump(&mut app.controller, &mut app.save_events);
            std::thread::yield_now();
        }
        let before = app.document().markers().len();
        let refused = mark(&helper, "4s").unwrap_err();
        assert_eq!(refused.reason(), Some(reasons::WINDOW_BUSY));
        mark_by_hand(app, 4.0);
        bench.window.settle();
        assert_eq!(bench.markers(), before + 1, "{intent:?}");
        assert_eq!(bench.window.app().save.question(), Some(intent));
    }
}

/// Человек соглашается потерять то, что видел. Правка, вышедшая, пока он целился в кнопку, в это не входит: о ней спросят ещё
/// раз.
#[test]
fn consent_to_lose_work_does_not_cover_an_edit_not_seen_yet() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    bench.saves_as(&helper, "Film.fcreator");
    mark(&helper, "1s").unwrap();
    bench.window.settle();
    let app = bench.window.app();
    let (controller, events) = (&mut app.controller, &mut app.save_events);
    app.save.request_new(controller, events);
    let asked = Some(PendingIntent::NewProject);
    assert_eq!(app.save.question(), asked);
    mark(&helper, "2s").unwrap();
    answer(bench.window.app(), UnsavedChoice::Discard);
    bench.window.settle();
    assert_eq!(bench.window.app().save.question(), asked);
    let marks = bench.markers();
    assert!(marks > 1, "обе правки целы: {marks}");
    answer(bench.window.app(), UnsavedChoice::Discard);
    bench.window.settle();
    assert_eq!(bench.window.app().save.question(), None);
    assert_eq!(bench.markers(), 0);
}

/// Диалог, в котором человек долго выбирает файл. За это время чужая программа правит открытый проект.
struct SlowPicker {
    /// `None` — человек передумал.
    chosen: Option<PathBuf>,
    meanwhile: Arc<Mutex<Option<Client>>>,
}

impl FilePicker for SlowPicker {
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        if let Some(helper) = self.meanwhile.lock().unwrap().take() {
            mark(&helper, "3s").unwrap();
        }
        self.chosen.clone()
    }
    fn pick_project_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn pick_media_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn pick_lut_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_font_file(&self) -> Option<PathBuf> {
        None
    }
    fn pick_video_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn pick_subtitles_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
}

#[test]
fn an_edit_made_while_the_person_picks_a_file_is_not_lost() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    let film = bench.saves_as(&helper, "Film.fcreator");
    let picker = SlowPicker {
        chosen: Some(film),
        meanwhile: Arc::new(Mutex::new(Some(helper))),
    };
    let app = bench.window.app();
    app.attach_save_flow(Box::new(AtomicProjectWriter::new()), Box::new(picker));
    let before = app.document().markers().len();
    app.save
        .request_open(&mut app.controller, &mut app.save_events);
    bench.window.settle();
    assert_eq!(bench.markers(), before + 1, "правка на месте");
    let app = bench.window.app();
    assert_eq!(app.save.question(), Some(PendingIntent::OpenProject));
    // Человек согласился её потерять: второй раз не спрашивают.
    answer(app, UnsavedChoice::Discard);
    app.wait_for_opening();
    bench.window.settle();
    assert_eq!(bench.window.app().save.question(), None);
    assert_eq!(bench.markers(), before);
}

/// На странице говорят словами, что программа сделала последним. Новое действие без слов сюда не проходит.
#[test]
fn every_action_has_words_for_the_person() {
    let mut bench = Bench::new();
    let session = bench.window.app().controller.host().session();
    let deeds = session
        .capabilities()
        .0
        .iter()
        .filter(|own| matches!(own.kind, CapabilityKind::Action | CapabilityKind::Job));
    let ids: Vec<_> = deeds.map(|own| own.id.as_str()).collect();
    for known in ["settings.set", "export.video", "player.play"] {
        assert!(ids.contains(&known), "нет действия {known}");
    }
    for id in ids {
        assert!(words::acted(id, None).is_some(), "нет слов для {id}");
        // О полке говорят, что на ней лежит: у каждой это свои слова.
        if id.starts_with("shelf.") {
            let told = ShelfName::ALL.map(|shelf| words::acted(id, Some(shelf)).unwrap());
            let different: BTreeSet<_> = told.iter().collect();
            assert_eq!(different.len(), told.len(), "{told:?}");
        }
    }
}

/// Нажимает кнопку по надписи: так её нажал бы человек. Ушедшую за край прокручивает на вид.
fn press(window: &mut Window, label: &str) {
    window.harness.get_by_label(label).scroll_to_me();
    window.settle();
    let place = window.harness.get_by_label(label).rect().center();
    window.click_at(place, egui::PointerButton::Primary, egui::Modifiers::NONE);
    window.settle();
}

fn open_page(window: &mut Window) {
    let app = window.app();
    app.open_settings();
    app.state.settings.page = SettingsPage::Connections;
    window.settle();
}

/// Весь путь руками: завёл программу, забрал секрет, дал право. Секрет показан один раз и уходит вместе с окном.
#[test]
fn a_connection_is_made_by_hand_on_the_page() {
    let mut window = Window::new();
    open_page(&mut window);
    press(&mut window, "Add connection…");
    press(&mut window, "Add");
    let view = window.app().door_view();
    let [made] = view.connectors.as_slice() else {
        panic!("ждали одну программу: {:?}", view.connectors);
    };
    assert_eq!(made.connector.name, "Program on this computer");
    assert_eq!(
        made.access.as_ref().map(|access| access.level),
        Some(Level::Suggest)
    );
    // Длинный секрет не выталкивает кнопку за край карточки.
    let page = window.harness.get_by_label("Turn off").rect();
    let copy = window.harness.get_by_label("Copy secret").rect();
    assert!(copy.right() <= page.right() + 80.0, "{copy:?} {page:?}");
    let secret = window
        .app()
        .state
        .settings
        .connections
        .secret
        .clone()
        .unwrap();
    assert!(
        window
            .harness
            .query_by_label(secret.secret.reveal())
            .is_some()
    );
    press(&mut window, "Edit");
    let view = window.app().door_view();
    let access = view.connectors[0].access.clone().unwrap();
    assert_eq!(access.level, Level::Edit);
    assert_eq!(access.export, Decision::Ask);
    window.app().state.settings.close();
    window.settle();
    open_page(&mut window);
    assert!(
        window
            .harness
            .query_by_label(secret.secret.reveal())
            .is_none()
    );
}

/// Программу удалили — и её секрет больше не предлагают: он никого не пустит.
#[test]
fn the_secret_of_a_removed_program_is_not_offered() {
    let mut window = Window::new();
    open_page(&mut window);
    press(&mut window, "Add connection…");
    press(&mut window, "Add");
    let connector = window.app().door_view().connectors[0].connector.id.clone();
    assert!(window.harness.query_by_label("Copy secret").is_some());
    let removed = DoorAction::Remove(connector);
    window
        .app()
        .apply_connections(ConnectionsAction::Ask(removed));
    window.settle();
    assert!(window.harness.query_by_label("Copy secret").is_none());
    assert!(window.app().door_view().connectors.is_empty());
}

/// Программа просит, плашка спрашивает, человек разрешает один раз: проходит ровно одна правка.
#[test]
fn a_request_waits_for_the_person_and_is_answered_on_the_card() {
    let mut bench = Bench::new();
    let helper = bench.helper();
    let app = bench.window.app();
    let connector = app.door_view().connectors[0].connector.id.clone();
    app.door
        .carry_out(DoorAction::SetGrants {
            connector,
            grants: Access::usual(Level::Suggest).grants(),
        })
        .unwrap();
    let before = bench.markers();
    bench.asks(&helper, "1.5s", "Allow once").unwrap();
    assert_eq!(bench.markers(), before + 1);
    // Согласие было одно: о следующей правке спрашивают снова.
    let refused = bench.asks(&helper, "2.5s", "Don’t allow").unwrap_err();
    let Error::Refused(refusal) = &refused else {
        panic!("ждали отказа ядра: {refused:?}");
    };
    assert_eq!(refusal.code, RefusalCode::Forbidden);
    assert_eq!(bench.markers(), before + 1);
}
