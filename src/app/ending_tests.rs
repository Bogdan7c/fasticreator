//! Окно закрывает система. Здесь это настоящий отдельный процесс, и сигнал ему шлёт настоящая система; нет у него только экрана:
//! кадров никто не заказывает, как у свёрнутого окна. Смотрят на файлы, которые после процесса остались.
use super::{ending::ENDS_WITHIN, *};
use crate::{
    curve_shelf::{CurveRequest, SavedCurve},
    editor::{EditorCommand, SaveState},
    ending::Stop,
    model::{keyframe::Easing, time::Time},
    project_file::{load_document, save_document},
    saving::Autosaving,
    session::{
        door::{Access, Level},
        project::{Lifetime, PLACE_ANSWERS_WITHIN, ProjectHome, SafePlaces},
    },
    shelves::ShelvesHome,
    test_support::TempDir,
    ui::confirm::CopyAnswer,
    workspace::{SettingsHome, WorkspaceStore},
};
use document::file_lock::FileLock;
use kernel::{Arrival, DiskFiles, Host, Link, Rights, Session, Standing, reasons};
use protocol::{
    ClientKind, ClientName, ConnectorId, EventNumber, Greeting, RequestId, Revision, ServerMessage,
    Value,
};
use rustix::process::{Pid, Signal, kill_process};
use serde_json::json;
use std::{
    io::{BufRead as _, BufReader, Write as _},
    os::unix::process::ExitStatusExt as _,
    path::{Path, PathBuf},
    process::{Child, ExitStatus, Stdio},
    sync::mpsc::channel,
    time::{Duration, Instant},
};

/// Так чужая программа внутри окна говорит о подтверждённой правке.
const CONFIRMED: &str = "confirmed";

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Папка, в которой живёт окно соседнего процесса. Есть переменная — этот процесс и есть окно.
const FOLDER: &str = "FASTICREATOR_TEST_WINDOW";
/// Что с окном не так.
const MOOD: &str = "FASTICREATOR_TEST_MOOD";
/// Главный поток окна больше ни на что не отвечает: так бывает, когда зависла видеокарта.
const HUNG: &str = "hung";
/// Автосохранение выключено.
const MANUAL: &str = "manual";
/// Вся работа — в рабочей ветке, и окно показывает её.
const IN_BRANCH: &str = "in-branch";
/// Чужая программа правит проект без остановки. Каждую подтверждённую правку она называет вслух.
const EDITED: &str = "edited";
/// Она же принимает в главную сделанное в своей ветке. Вслух называет принятое.
const ACCEPTED: &str = "accepted";
/// Столько меток ждут принятия: до конца окна их не перебрать.
const MARKS_AHEAD: u64 = 5000;
/// Человек только что положил вещь на полку, и записать её ещё не успели.
const SHELVED: &str = "shelved";
/// Личная папка закрыта, а временная папка системы лежит в памяти.
const IN_MEMORY: &str = "in-memory";

/// Окно в соседнем процессе. Упала проверка — процесса после неё не остаётся.
struct Editor {
    program: Child,
    said: BufReader<std::process::ChildStdout>,
    /// Его личные папки. Отдельно от проекта: там смотрят, что осталось лежать.
    _home: TempDir,
}

impl Editor {
    /// Запускает окно в этой папке. Если в ней лежит `film.fcreator`, окно его открывает; в проекте к этому мигу на две метки
    /// больше, чем в файле.
    fn start(folder: &TempDir, mood: &str) -> Self {
        Self::start_telling(folder, mood, Stdio::inherit())
    }

    /// `errors` — куда окно жалуется.
    fn start_telling(folder: &TempDir, mood: &str, errors: Stdio) -> Self {
        // Окно запускают так, как его открыли бы из меню. Тот, кто запустил сами проверки, мог часть сигналов не слушать (`nohup`,
        // дело в фоне), и без этого глухота досталась бы и окну.
        let mut program = std::process::Command::new("env");
        program
            .arg("--default-signal=TERM,HUP,INT")
            .arg(std::env::current_exe().unwrap());
        Self::start_as(program, folder, mood, errors)
    }

    fn start_as(
        mut program: std::process::Command,
        folder: &TempDir,
        mood: &str,
        errors: Stdio,
    ) -> Self {
        program
            .args([
                "--exact",
                "app::ending_tests::the_window_itself",
                "--nocapture",
            ])
            .env(FOLDER, folder.path())
            .env(MOOD, mood);
        let home = TempDir::new("window-home");
        let mut program = engine::test_program::lives_in(&mut program, home.path())
            .stdout(Stdio::piped())
            .stderr(errors)
            .spawn()
            .unwrap();
        let said = BufReader::new(program.stdout.take().unwrap());
        let mut editor = Self {
            program,
            said,
            _home: home,
        };
        editor.hear("ready");
        editor
    }

    fn hear(&mut self, wanted: &str) {
        let mut line = String::new();
        while self.said.read_line(&mut line).unwrap() > 0 {
            // Сам `cargo test` пишет сюда же, и его начало строки может оказаться перед нашим словом.
            if line.trim_end().ends_with(wanted) {
                return;
            }
            line.clear();
        }
        panic!("окно не сказало «{wanted}»: {:?}", self.program.wait());
    }

    fn send(&self, signal: Signal) {
        kill_process(Pid::from_child(&self.program), signal).unwrap();
    }

    fn ended(mut self) -> ExitStatus {
        let until = Instant::now() + PATIENCE;
        loop {
            if let Some(status) = self.program.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < until, "окно не закончило");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        // Кончился сам — и хорошо.
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

fn mark(app: &mut EditorApp, at: f64) {
    let at = Time::try_from_secs_f64(at).unwrap();
    let marker = EditorAction::Command(EditorCommand::AddMarker { at });
    app.apply_actions(vec![marker]);
}

fn settings_in(folder: &Path) -> PathBuf {
    folder.join("workspace.toml")
}

fn app_in(folder: &Path) -> EditorApp {
    let settings = SettingsHome::at(settings_in(folder));
    let document = Fixture::default_fixture().into_project();
    let services = EngineServices::for_tests();
    let homes = (settings, ShelvesHome::in_folder(folder));
    let mut app = EditorApp::build(AppConfig::default(), document, homes, services).unwrap();
    app.keep_copies_in(SafePlaces::within(folder));
    app
}

/// Не проверка, а само окно: остальные проверки запускают его отдельным процессом. Просто так оно ничего не делает.
#[test]
fn the_window_itself() {
    let Some(folder) = std::env::var_os(FOLDER).map(PathBuf::from) else {
        return;
    };
    let mood = std::env::var(MOOD).unwrap();
    let mut app = app_in(&folder);
    if mood == IN_MEMORY {
        app.keep_copies_in(places_in_memory(&folder));
    }
    let every = Duration::from_secs(600);
    let is_on = mood != MANUAL;
    app.save.save_itself(Autosaving { is_on, every });
    let film = folder.join("film.fcreator");
    if film.exists() {
        app.save
            .open_at_start(film, &mut app.controller, &mut app.save_events);
        app.wait_for_opening();
    }
    if mood == IN_BRANCH {
        let made = app.controller.make_variant("Bright").unwrap();
        assert!(app.show_variant(made));
    }
    mark(&mut app, 101.0);
    mark(&mut app, 102.0);
    // Настройка изменена, а срок её записи ещё не вышел.
    app.change_settings(|own| own.hover_previews = !own.hover_previews);
    if mood.contains(SHELVED) {
        // Рук у полок здесь нет, и кадров тоже: просьба остаётся тому, кто прощается.
        save_a_curve(&mut app);
    }
    let (calls, called) = channel();
    let ask = move || calls.send(()).unwrap();
    app.end_with_the_system(Stop::on_signals().unwrap(), ask)
        .unwrap();
    println!("ready");
    std::io::stdout().flush().unwrap();
    // Только теперь: сказанного раньше проверка ещё не слушала, и подтверждённых вышло бы меньше, чем меток.
    if mood.contains(EDITED) {
        edit_without_a_pause(app.controller.host());
    }
    if mood.contains(ACCEPTED) {
        accept_without_a_pause(app.controller.host());
    }
    called.recv().unwrap();
    if mood.contains(HUNG) {
        println!("asked");
        std::io::stdout().flush().unwrap();
        loop {
            std::thread::sleep(PATIENCE);
        }
    }
    // Правка, которая вышла, пока окно прощалось.
    mark(&mut app, 103.0);
    if app.end_by_system() == Farewell::PersonDecides {
        println!("undecided");
        std::io::stdout().flush().unwrap();
        loop {
            std::thread::sleep(PATIENCE);
        }
    }
    // Как оболочка, когда окна на экране уже нет.
    let (settings, shelves) = (app.settings_home(), app.shelves_home());
    drop(app);
    settings.write_last(&|| false);
    shelves.finish(&|| false);
}

fn save_a_curve(app: &mut EditorApp) {
    let curve = SavedCurve {
        name: "Last".to_owned(),
        easing: Easing::Hold,
    };
    app.state.curves.ask(CurveRequest::Save(curve));
    app.follow_curve_requests();
}

/// Полка плавностей окна, которое живёт в этой папке.
fn curves_in(folder: &Path) -> PathBuf {
    folder.join("config/curves.json")
}

/// Чужая программа внутри окна, у которой есть права на всё.
fn program_in_a_hurry(host: &Host) -> (Session, Link) {
    let connector = ConnectorId::new("hurry").unwrap();
    let grants = Access::usual(Level::Edit).grants();
    host.set_rights(&connector, Rights::read(&DiskFiles, grants));
    let session = host.session();
    let arrival = Arrival {
        greeting: Greeting {
            version: protocol::VERSION,
            name: ClientName::new("In a hurry").unwrap(),
            resume: None,
            deliveries: Vec::new(),
        },
        standing: Standing::Guest(connector),
        kind: ClientKind::Program,
        deliveries: Vec::new(),
    };
    let link = session.connect(arrival).unwrap().link;
    (session, link)
}

/// Просьба о метке: у каждой своё место.
fn mark_in(variant: u64, number: u64, expected: Revision) -> Value {
    json!({
        "do": "edit", "operation": format!("hurry-{number}"), "place": { "variant": variant }, "expected": expected,
        "commands": [{ "op": "marker.add", "input": { "at": format!("{}s", 200 + number) } }],
    })
}

fn told((session, link): &(Session, Link), request: Value) -> ServerMessage {
    let request = serde_json::from_value(request).unwrap();
    session.handle(*link, RequestId(1), request)
}

/// Причина отказа. `None` — сделано.
fn refused(program: &(Session, Link), request: Value) -> Option<String> {
    match told(program, request) {
        ServerMessage::Receipt { .. } | ServerMessage::Done { .. } => None,
        ServerMessage::Refused { refusal, .. } => Some(refusal.reason.unwrap().into()),
        other => panic!("{other:?}"),
    }
}

fn seen_by(program: &(Session, Link)) -> EventNumber {
    match told(program, json!({ "do": "situation" })) {
        ServerMessage::Situation { situation, .. } => situation.event,
        other => panic!("{other:?}"),
    }
}

/// Просьбы она шлёт одну за другой, пока жив процесс.
fn edit_without_a_pause(host: &Host) {
    let program = program_in_a_hurry(host);
    let expected = host.revision();
    std::thread::spawn(move || {
        let mut number = 0;
        loop {
            number += 1;
            let refusal = refused(&program, mark_in(1, number, expected));
            println!("{}", refusal.as_deref().unwrap_or(CONFIRMED));
        }
    });
}

/// То же в ветках: метки давно стоят в своей, а в главную попадают принятием, по одной. Отказали — она просит о той же ещё раз.
fn accept_without_a_pause(host: &Host) {
    let program = program_in_a_hurry(host);
    // Проект за это время не сменится: одного взгляда на него хватит всем просьбам.
    let seen = seen_by(&program);
    let act = move |number: usize, action: &str, input: Value| {
        json!({
            "do": "act", "operation": format!("{action}-{number}"), "action": action, "seen": seen, "input": input,
        })
    };
    let make = act(0, "variant.make", json!({ "name": "In a hurry" }));
    let made = match told(&program, make) {
        ServerMessage::Done { output, .. } => output["id"].clone(),
        other => panic!("{other:?}"),
    };
    let marks = (1..=MARKS_AHEAD).map(
        |number| json!({ "op": "marker.add", "input": { "at": format!("{}s", 200 + number) } }),
    );
    let edit = json!({
        "do": "edit", "operation": "marks", "place": { "variant": made }, "expected": host.revision(),
        "commands": marks.collect::<Vec<_>>(),
    });
    let ServerMessage::Receipt { receipt, .. } = told(&program, edit) else {
        panic!("метки не встали");
    };
    // Принимают из одной и той же версии ветки: с метками в неё больше не пишут.
    let seen = receipt.revision;
    let marks: Vec<_> = receipt.created.into_iter().map(|own| own.object).collect();
    std::thread::spawn(move || {
        let (mut number, mut taken) = (0, 0);
        loop {
            number += 1;
            let mark = json!({ "only": [{ "object": marks[taken] }] });
            let input = json!({ "from": made, "at": seen, "choice": mark });
            let refusal = refused(&program, act(number, "variant.accept", input));
            taken += usize::from(refusal.is_none());
            println!("{}", refusal.as_deref().unwrap_or(CONFIRMED));
        }
    });
}

fn places_in_memory(folder: &Path) -> SafePlaces {
    let places = SafePlaces::of(Some(folder.join("closed")), [folder.join("memory")]);
    places.that_live(Lifetime::UntilRestart)
}

fn film_in(folder: &TempDir) -> PathBuf {
    let path = folder.file("film.fcreator");
    let film = Fixture::default_fixture().into_project();
    save_document(&film, &path, &AtomicProjectWriter::new()).unwrap();
    path
}

fn markers_in(path: &Path) -> usize {
    load_document(path).unwrap().document.markers().len()
}

fn copies_in(folder: &TempDir) -> Vec<PathBuf> {
    SafePlaces::within(folder.path()).untold(&[])
}

/// Свой файл у проекта есть. По любому из трёх сигналов в нём лежит всё подтверждённое, рядом не остаётся ни копий, ни замка, а
/// настройка, которая ждала записи, записана.
#[test]
fn a_signal_leaves_all_the_work_in_the_file() {
    for signal in [Signal::TERM, Signal::HUP, Signal::INT] {
        let folder = TempDir::new("window-signal");
        let film = film_in(&folder);
        let editor = Editor::start(&folder, "");
        assert_eq!(markers_in(&film), 0, "до сигнала в файле прежнее");
        editor.send(signal);
        assert!(editor.ended().success(), "{signal:?}");
        assert_eq!(markers_in(&film), 3, "{signal:?}");
        assert_eq!(folder.entries(), ["film.fcreator", "workspace.toml"]);
        let settings = WorkspaceStore::at(folder.file("workspace.toml")).load();
        let usual = crate::workspace::WorkspaceSettings::default();
        assert_ne!(
            settings.contents.settings.hover_previews,
            usual.hover_previews
        );
    }
}

/// Файла у проекта нет. Работа ложится копией в личную папку, а следующий запуск говорит о ней и открывает её.
#[test]
fn work_without_a_file_is_offered_at_the_next_start() {
    let folder = TempDir::new("window-unnamed");
    let editor = Editor::start(&folder, "");
    editor.send(Signal::TERM);
    assert!(editor.ended().success());
    let [copy] = &copies_in(&folder)[..] else {
        panic!("копия одна: {:?}", copies_in(&folder));
    };
    let name = copy.file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("Untitled"), "{name}");
    assert_eq!(markers_in(copy), 3, "и то, что вышло, пока окно прощалось");

    let mut next = app_in(folder.path());
    let context = egui::Context::default();
    let draw = |app: &mut EditorApp, time| tests::run_frame(&context, app, Vec::new(), time);
    draw(&mut next, 0.0);
    let texts = draw(&mut next, 0.1);
    let shown = |text: &str| texts.iter().any(|shown| shown == text);
    assert!(shown(notices::KEPT_COPY_TITLE), "{texts:?}");
    assert!(shown("Open") && shown("Show in folder"));
    next.answer_copy_question(CopyAnswer::Open);
    next.wait_for_opening();
    assert_eq!(next.document().markers().len(), 3);
    assert_eq!(next.save.location(), None, "копия проекту не дом");
    assert_eq!(next.controller.save_state(), SaveState::Dirty);
    assert!(
        SafePlaces::within(folder.path()).untold_now(&[]).is_empty(),
        "пока она открыта, другим окнам её не предлагают"
    );
}

/// Сколько меток в главной и в единственной ветке файла. Ветка заодно и та, которую покажут.
fn markers_beside(path: &Path) -> (usize, usize) {
    let loaded = load_document(path).unwrap();
    let [branch] = &loaded.variants.list[..] else {
        panic!("ветка одна: {:?}", loaded.variants.list.len());
    };
    assert_eq!(loaded.variants.shown, branch.id);
    let marks = |document: &Project| document.markers().len();
    (marks(&loaded.document), marks(&branch.document))
}

/// Работают в ветке, а главную не трогали. Ложится всё и всюду: в свой файл; копией, если файла нет; копией же, если файл изменила другая
/// программа. Открытая копия показывает ту же ветку.
#[test]
fn a_signal_does_not_take_the_work_of_a_branch() {
    let folder = TempDir::new("window-branch");
    let film = film_in(&folder);
    let editor = Editor::start(&folder, IN_BRANCH);
    editor.send(Signal::TERM);
    assert!(editor.ended().success());
    assert_eq!(markers_beside(&film), (0, 3));
    assert_eq!(folder.entries(), ["film.fcreator", "workspace.toml"]);

    let folder = TempDir::new("window-branch-foreign");
    let film = film_in(&folder);
    let editor = Editor::start(&folder, IN_BRANCH);
    std::fs::write(&film, "someone's work").unwrap();
    editor.send(Signal::TERM);
    assert!(editor.ended().success());
    assert_eq!(std::fs::read(&film).unwrap(), b"someone's work");
    assert_eq!(markers_beside(&copies_in(&folder)[0]), (0, 3));

    let folder = TempDir::new("window-branch-unnamed");
    let editor = Editor::start(&folder, IN_BRANCH);
    editor.send(Signal::TERM);
    assert!(editor.ended().success());
    assert_eq!(markers_beside(&copies_in(&folder)[0]), (0, 3));
    let mut next = app_in(folder.path());
    next.answer_copy_question(CopyAnswer::Open);
    next.wait_for_opening();
    assert_eq!(next.controller.variants().len(), 2);
    assert_ne!(next.controller.variant(), protocol::VariantId::MAIN);
    assert_eq!(next.document().markers().len(), 3);
    assert_eq!(next.controller.save_state(), SaveState::Dirty);
}

/// Закрыли терминал, из которого окно запускали: рассказать, где лежит копия, уже некому. Работе это не вредит.
#[test]
fn a_closed_terminal_does_not_take_the_work_with_it() {
    let folder = TempDir::new("window-terminal");
    let (nobody, closed) = std::io::pipe().unwrap();
    drop(nobody);
    let editor = Editor::start_telling(&folder, "", closed.into());
    editor.send(Signal::HUP);
    assert!(editor.ended().success());
    assert_eq!(markers_in(&copies_in(&folder)[0]), 3);
}

/// Окно нарочно отвязали от терминала через `nohup`: закрытый терминал его не касается, а просьба системы — по-прежнему да.
#[test]
fn a_window_told_not_to_hear_the_terminal_does_not_hear_it() {
    let folder = TempDir::new("window-nohup");
    let film = film_in(&folder);
    let mut shell = std::process::Command::new("sh");
    let deaf = "trap '' HUP; exec \"$0\" \"$@\"";
    shell
        .args(["-c", deaf])
        .arg(std::env::current_exe().unwrap());
    let mut editor = Editor::start_as(shell, &folder, "", Stdio::inherit());
    editor.send(Signal::HUP);
    std::thread::sleep(Duration::from_millis(300));
    assert!(editor.program.try_wait().unwrap().is_none(), "окно ушло");
    assert_eq!(markers_in(&film), 0);
    editor.send(Signal::TERM);
    assert!(editor.ended().success());
    assert_eq!(markers_in(&film), 3);
}

/// Автосохранение выключено: своего файла без просьбы не трогают, а работа не пропадает.
#[test]
fn a_file_saved_by_hand_is_left_alone() {
    let folder = TempDir::new("window-manual");
    let film = film_in(&folder);
    let before = std::fs::read(&film).unwrap();
    let editor = Editor::start(&folder, MANUAL);
    editor.send(Signal::TERM);
    assert!(editor.ended().success());
    assert_eq!(std::fs::read(&film).unwrap(), before);
    let copies = copies_in(&folder);
    assert_eq!(copies.len(), 1);
    // Последняя правка вышла, когда копия уже лежала: та, что с ней, легла рядом, а прежняя убрана.
    let name = copies[0].file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("film"), "{name}");
    assert_eq!(markers_in(&copies[0]), 3);
}

/// В свой файл не записать: его изменила другая программа, или папка только для чтения. Чужое цело, своё лежит копией.
#[test]
fn what_cannot_go_into_the_file_is_kept_aside() {
    use std::os::unix::fs::PermissionsExt as _;
    for is_foreign in [true, false] {
        let (folder, project) = (TempDir::new("window-aside"), TempDir::new("window-locked"));
        let film = film_in(&project);
        std::os::unix::fs::symlink(&film, folder.file("film.fcreator")).unwrap();
        let editor = Editor::start(&folder, "");
        if is_foreign {
            std::fs::write(&film, "someone's work").unwrap();
        } else {
            let locked = std::fs::Permissions::from_mode(0o500);
            std::fs::set_permissions(project.path(), locked).unwrap();
        }
        let before = std::fs::read(&film).unwrap();
        editor.send(Signal::TERM);
        assert!(editor.ended().success());
        assert_eq!(std::fs::read(&film).unwrap(), before);
        let copies = copies_in(&folder);
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(markers_in(&copies[0]), 3);
    }
}

/// Главный поток окна завис. Работу бережёт другой, и ждать ей никого не нужно; а второй сигнал кончает процесс сразу.
#[test]
fn a_hung_window_still_keeps_the_work_and_obeys_the_second_signal() {
    let folder = TempDir::new("window-hung");
    let film = film_in(&folder);
    let mut editor = Editor::start(&folder, HUNG);
    editor.send(Signal::TERM);
    // Главный поток зовут сразу, а пишут, не дожидаясь его ответа.
    editor.hear("asked");
    let until = Instant::now() + PATIENCE;
    while markers_in(&film) != 2 {
        assert!(Instant::now() < until, "работу так и не записали");
        std::thread::sleep(Duration::from_millis(2));
    }
    let asked = Instant::now();
    editor.send(Signal::TERM);
    assert!(editor.ended().success());
    assert!(asked.elapsed() < Duration::from_secs(5), "второй раз ждали");
    assert_eq!(
        folder.entries(),
        ["film.fcreator", "workspace.toml"],
        "замок отпущен, и настройки записаны без главного потока"
    );
}

/// Хозяина файла убили на месте, проститься он не успел. Держать файл больше некому, и следующий пишет в него как в свой.
#[test]
fn a_killed_window_holds_nobody() {
    let folder = TempDir::new("window-killed");
    let film = film_in(&folder);
    let editor = Editor::start(&folder, "");
    let home = ProjectHome::default();
    let trouble = |home: &ProjectHome| home.read(film.clone()).unwrap().place.trouble();
    assert_eq!(trouble(&home), Some(FileTrouble::OpenElsewhere));
    editor.send(Signal::KILL);
    assert_eq!(editor.ended().signal(), Some(9));
    assert_eq!(trouble(&home), None);
    let mut next = app_in(folder.path());
    next.save
        .open_at_start(film.clone(), &mut next.controller, &mut next.save_events);
    next.wait_for_opening();
    mark(&mut next, 1.0);
    assert_eq!(next.end_by_system(), Farewell::Done);
    assert_eq!(markers_in(&film), 1);
    assert_eq!(folder.entries().first().unwrap(), "film.fcreator");
}

/// Файл открыт в соседнем процессе. Окно его не трогает, даже когда заканчивает само: работа ложится в сторону.
#[test]
fn an_ending_window_does_not_write_into_a_file_of_another_process() {
    let folder = TempDir::new("window-two");
    let film = film_in(&folder);
    let editor = Editor::start(&folder, "");
    let other = TempDir::new("window-two-other");
    let mut second = app_in(other.path());
    second.save.open_at_start(
        film.clone(),
        &mut second.controller,
        &mut second.save_events,
    );
    second.wait_for_opening();
    mark(&mut second, 1.0);
    assert_eq!(second.end_by_system(), Farewell::Done);
    assert_eq!(markers_in(&film), 0);
    assert_eq!(markers_in(&copies_in(&other)[0]), 1);
    editor.send(Signal::TERM);
    assert!(editor.ended().success());
    assert_eq!(markers_in(&film), 3);
}

/// Личная папка зависла: запись копии оттуда не возвращается. Второй просьбе это не помеха, и работа лежит в следующем месте.
#[test]
fn a_hung_personal_folder_does_not_hold_the_ending() {
    let folder = TempDir::new("window-hung-folder");
    let copies = folder.file("Unsaved projects");
    std::fs::create_dir(&copies).unwrap();
    let editor = Editor::start(&folder, "");
    // Канал вместо черновика: открыть его для записи нельзя, пока никто не читает, и попытка висит вечно.
    let process = editor.program.id();
    let drafts = (0..300).map(|number| format!("Untitled.fcreator.{process}.{number}.tmp"));
    let made = std::process::Command::new("mkfifo")
        .current_dir(&copies)
        .args(drafts)
        .status();
    assert!(made.unwrap().success());
    editor.send(Signal::TERM);
    std::thread::sleep(Duration::from_millis(100));
    let asked = Instant::now();
    editor.send(Signal::TERM);
    editor.ended();
    // Не услышь её поток, который пишет копию, он ждал бы полного срока этого места.
    let waited = asked.elapsed();
    assert!(waited < PLACE_ANSWERS_WITHIN * 3 / 4, "ждали {waited:?}");
    // Занятый компьютер и вторую может не успеть за свой срок: тогда рядом ляжет ещё одна, и это не беда.
    assert!(!copies_in(&folder).is_empty(), "а вторая попытка удалась");
}

/// Диск полон: проекту на нём места нет, а короткой записке ещё есть. Сама себя такая работа не выбрасывает: окно спрашивает человека и
/// ждёт, сколько бы ни прошло. Попросили второй раз — уходит, а о пропаже рассказывает следующий запуск, один раз.
#[test]
fn work_that_fits_nowhere_waits_for_the_person() {
    let folder = TempDir::new("window-full-disk");
    let film = film_in(&folder);
    let before = std::fs::read(&film).unwrap();
    let mut shell = std::process::Command::new("sh");
    // Больше килобайта этому процессу не записать ни в один файл.
    let full = "trap '' XFSZ; ulimit -f 1; exec \"$0\" \"$@\"";
    shell
        .args(["-c", full])
        .arg(std::env::current_exe().unwrap());
    let mut editor = Editor::start_as(shell, &folder, "", Stdio::inherit());
    editor.send(Signal::TERM);
    editor.hear("undecided");
    std::thread::sleep(ENDS_WITHIN + Duration::from_secs(1));
    assert!(editor.program.try_wait().unwrap().is_none(), "окно ушло");
    editor.send(Signal::TERM);
    let asked = Instant::now();
    assert!(!editor.ended().success(), "о потере говорит и код");
    assert!(asked.elapsed() < Duration::from_secs(5), "второй раз ждали");
    assert_eq!(std::fs::read(&film).unwrap(), before);
    assert!(copies_in(&folder).is_empty());

    let mut next = app_in(folder.path());
    let context = egui::Context::default();
    let draw = |app: &mut EditorApp, time| tests::run_frame(&context, app, Vec::new(), time);
    draw(&mut next, 0.0);
    let texts = draw(&mut next, 0.1);
    assert!(texts.iter().any(|text| text == notices::LOST_TITLE));
    let named = |text: &String| text.starts_with("\u{201c}film\u{201d}: ");
    assert!(texts.iter().any(named), "{texts:?}");
    next.lost_work_is_told();
    next.controller.home().wait_until_tidy();
    assert!(SafePlaces::within(folder.path()).lost().is_empty());
}

/// Копия поместилась только в память компьютера, и его как раз гасят. Окно не уходит само, а по второй просьбе уходит с ошибкой. Компьютер
/// так и не выключили — о копии спросят, и ни о какой пропаже речи нет.
#[test]
fn a_copy_in_memory_does_not_let_the_window_go() {
    let folder = TempDir::new("window-in-memory");
    let closed = std::os::unix::fs::PermissionsExt::from_mode(0o500);
    std::fs::create_dir(folder.file("memory")).unwrap();
    std::fs::create_dir(folder.file("closed")).unwrap();
    std::fs::set_permissions(folder.file("closed"), closed).unwrap();
    let mut editor = Editor::start(&folder, IN_MEMORY);
    editor.send(Signal::TERM);
    editor.hear("undecided");
    std::thread::sleep(Duration::from_millis(200));
    assert!(editor.program.try_wait().unwrap().is_none(), "окно ушло");
    editor.send(Signal::TERM);
    assert!(!editor.ended().success(), "работа ещё не сохранена");
    let places = places_in_memory(folder.path());
    assert!(places.lost().is_empty());
    let copies = places.untold(&[]);
    assert_eq!(markers_in(&copies[0]), 3);
}

/// Чужая программа правит без остановки, сразу в главной или принимая из своей ветки, а систему просят закончить. На что ответили
/// «готово», то лежит в файле, сколько бы запись ни ждала диска, — и у живого окна, и у зависшего; остальным честно отказано.
#[test]
fn what_the_window_confirmed_at_its_end_is_in_the_file() {
    let moods = [
        (EDITED, 3),
        ("edited hung", 2),
        (ACCEPTED, 3),
        ("accepted hung", 2),
    ];
    for (mood, own) in moods {
        let folder = TempDir::new("window-edited");
        let film = film_in(&folder);
        let mut editor = Editor::start(&folder, mood);
        // Настройки держит другая программа: до самого конца окну есть чего ждать и после записи проекта.
        let _turn = FileLock::take(&settings_in(folder.path())).unwrap();
        let (mut confirmed, mut refused) = (0, 0);
        for line in (&mut editor.said).lines() {
            let line = line.unwrap();
            let ask = || kill_process(Pid::from_child(&editor.program), Signal::TERM).unwrap();
            match line.as_str() {
                CONFIRMED => {
                    confirmed += 1;
                    if confirmed == 20 {
                        ask();
                    }
                }
                reasons::SESSION_CLOSING => refused += 1,
                // Главный поток не отвечает, и ждать его незачем.
                "asked" => ask(),
                _ => {}
            }
        }
        editor.ended();
        assert!(refused > 0, "{mood}: отказа не было");
        assert_eq!(markers_in(&film), own + confirmed, "{mood}");
    }
}

/// Настройку сменили, а записать её не дали: файл в это время сломали. Уходя, окно говорит об этом в терминал, файла не трогает и
/// ничего рядом не оставляет.
#[test]
fn a_setting_that_could_not_be_written_is_named_in_the_terminal() {
    const DAMAGED: &str = "version = 2\n[noise\n";
    let folder = TempDir::new("window-settings-damaged");
    film_in(&folder);
    let mut editor = Editor::start_telling(&folder, "", Stdio::piped());
    let complains = editor.program.stderr.take().unwrap();
    std::fs::write(settings_in(folder.path()), DAMAGED).unwrap();
    editor.send(Signal::TERM);
    assert!(editor.ended().success());
    let said = std::io::read_to_string(complains).unwrap();
    assert!(said.contains("mistake on line 2"), "{said}");
    assert!(said.contains("changes are lost"), "{said}");
    assert_eq!(folder.entries(), ["film.fcreator", "workspace.toml"]);
    let left = std::fs::read_to_string(settings_in(folder.path())).unwrap();
    assert_eq!(left, DAMAGED);
}

/// Вещь, которую человек положил на полку перед самым концом, ложится на диск: и когда окно прощается само, и когда его главный поток завис.
#[test]
fn what_was_put_on_a_shelf_just_before_the_end_is_kept() {
    for mood in [SHELVED, "shelved hung"] {
        let folder = TempDir::new("window-shelf-end");
        film_in(&folder);
        let editor = Editor::start(&folder, mood);
        assert!(!curves_in(folder.path()).exists());
        editor.send(Signal::TERM);
        assert!(editor.ended().success(), "{mood}");
        let written = std::fs::read_to_string(curves_in(folder.path())).unwrap();
        assert!(written.contains("\"Last\""), "{mood}: {written}");
    }
}

/// Файл полки держит другая программа: окно на экране из-за этого не остаётся, а когда файл отпустили, просьба исполнена.
#[test]
fn a_busy_shelf_does_not_hold_the_closing_window() {
    let folder = TempDir::new("window-shelf-busy");
    let mut app = app_in(folder.path());
    app.keep_shelves().unwrap();
    let file = curves_in(folder.path());
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let turn = FileLock::take(&file).unwrap();
    save_a_curve(&mut app);
    app.save.close_losing_all(&app.controller);
    let began = Instant::now();
    assert!(app.follow_close_approval(&egui::Context::default()));
    let shelves = app.shelves_home();
    drop(app);
    let window_held = began.elapsed();
    assert!(window_held < Duration::from_secs(1), "{window_held:?}");
    let releasing = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        drop(turn);
    });
    assert!(shelves.finish(&|| false));
    releasing.join().unwrap();
    assert!(std::fs::read_to_string(&file).unwrap().contains("\"Last\""));
}

/// Файл настроек держит другая программа. Окно из-за этого на экране не остаётся: ждут файла, когда его уже нет, и не дольше срока.
#[test]
fn a_busy_settings_file_does_not_hold_the_closing_window() {
    let folder = TempDir::new("window-settings-busy");
    let mut app = app_in(folder.path());
    app.keep_settings().unwrap();
    app.change_settings(|own| own.noise.strength = 33);
    let turn = FileLock::take(&settings_in(folder.path())).unwrap();
    app.save.close_losing_all(&app.controller);
    let context = egui::Context::default();
    let began = Instant::now();
    assert!(app.follow_close_approval(&context));
    let settings = app.settings_home();
    drop(app);
    let window_held = began.elapsed();
    assert!(window_held < Duration::from_secs(1), "{window_held:?}");

    assert!(!settings.write_last(&|| false));
    let whole = began.elapsed();
    assert!(whole < Duration::from_secs(6), "{whole:?}");
    drop(turn);
}
