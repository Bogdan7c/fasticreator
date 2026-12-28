//! Окно закрывает система. Здесь это настоящий отдельный процесс, и сигнал ему шлёт настоящая система; нет у него только экрана:
//! кадров никто не заказывает, как у свёрнутого окна. Смотрят на файлы, которые после процесса остались.
use super::{ending::ENDS_WITHIN, *};
use crate::{
    editor::{EditorCommand, SaveState},
    ending::Stop,
    model::time::Time,
    project_file::{load_document, save_document},
    saving::Autosaving,
    session::project::{Lifetime, PLACE_ANSWERS_WITHIN, ProjectHome, SafePlaces},
    test_support::TempDir,
    ui::confirm::CopyAnswer,
    workspace::{SettingsHome, WorkspaceStore},
};
use document::file_lock::FileLock;
use rustix::process::{Pid, Signal, kill_process};
use std::{
    io::{BufRead as _, BufReader, Write as _},
    os::unix::process::ExitStatusExt as _,
    path::{Path, PathBuf},
    process::{Child, ExitStatus, Stdio},
    sync::mpsc::channel,
    time::{Duration, Instant},
};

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
/// Личная папка закрыта, а временная папка системы лежит в памяти.
const IN_MEMORY: &str = "in-memory";

/// Окно в соседнем процессе. Упала проверка — процесса после неё не остаётся.
struct Editor {
    program: Child,
    said: BufReader<std::process::ChildStdout>,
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
        let mut program = program
            .args([
                "--exact",
                "app::ending_tests::the_window_itself",
                "--nocapture",
            ])
            .env(FOLDER, folder.path())
            .env(MOOD, mood)
            .stdout(Stdio::piped())
            .stderr(errors)
            .spawn()
            .unwrap();
        let said = BufReader::new(program.stdout.take().unwrap());
        let mut editor = Self { program, said };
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

/// Есть такая папка — настройки лежат в ней: её можно закрыть, не закрывая остального.
const OWN_SETTINGS: &str = "settings";

fn settings_in(folder: &Path) -> PathBuf {
    let own = folder.join(OWN_SETTINGS);
    let folder = if own.exists() { &own } else { folder };
    folder.join("workspace.toml")
}

fn app_in(folder: &Path) -> EditorApp {
    let settings = SettingsHome::at(settings_in(folder)).bring_back(&SafePlaces::within(folder));
    let document = Fixture::default_fixture().into_project();
    let services = EngineServices::for_tests();
    let mut app = EditorApp::build(AppConfig::default(), document, settings, services).unwrap();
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
        app.save.open_file(film, &mut app.save_events);
        app.flush_save_events();
    }
    mark(&mut app, 101.0);
    mark(&mut app, 102.0);
    // Настройка изменена, а срок её записи ещё не вышел.
    app.change_settings(|own| own.hover_previews = !own.hover_previews);
    let (calls, called) = channel();
    let ask = move || calls.send(()).unwrap();
    app.end_with_the_system(Stop::on_signals().unwrap(), ask)
        .unwrap();
    println!("ready");
    std::io::stdout().flush().unwrap();
    called.recv().unwrap();
    if mood == HUNG {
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
    assert_eq!(copy.file_name().unwrap(), "Untitled.fcreator");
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
    assert_eq!(next.document().markers().len(), 3);
    assert_eq!(next.save.location(), None, "копия проекту не дом");
    assert_eq!(next.controller.save_state(), SaveState::Dirty);
    assert!(
        copies_in(&folder).is_empty(),
        "пока она открыта, другим окнам её не предлагают"
    );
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
    assert_eq!(copies[0].file_name().unwrap(), "film.fcreator");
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
    // Главный поток просят закончить уже после записи.
    editor.hear("asked");
    assert_eq!(markers_in(&film), 2);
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
    next.save.open_file(film.clone(), &mut next.save_events);
    next.flush_save_events();
    mark(&mut next, 1.0);
    assert_eq!(next.end_by_system(), Farewell::Done);
    assert_eq!(markers_in(&film), 1);
    next.take_last_settings().unwrap().wait(&|| false);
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
    second.save.open_file(film.clone(), &mut second.save_events);
    second.flush_save_events();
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

/// Настройку сменили, а записать её не дали: папка закрыта. Окно — и живое, и зависшее — уходит, а выбор человека действует при
/// следующем запуске и ложится в файл. Человеку об этом сказано.
#[test]
fn a_setting_that_could_not_be_written_is_back_at_the_next_start() {
    for mood in ["", HUNG] {
        let folder = TempDir::new("window-settings-closed");
        film_in(&folder);
        let own = folder.file(OWN_SETTINGS);
        std::fs::create_dir(&own).unwrap();
        let close = |mode| {
            let rights = std::os::unix::fs::PermissionsExt::from_mode(mode);
            std::fs::set_permissions(&own, rights).unwrap();
        };
        close(0o500);
        let mut editor = Editor::start_telling(&folder, mood, Stdio::piped());
        let complains = editor.program.stderr.take().unwrap();
        editor.send(Signal::TERM);
        editor.ended();
        let said = std::io::read_to_string(complains).unwrap();
        assert!(said.contains("The next start brings them back"), "{said}");
        close(0o700);

        let usual = crate::workspace::WorkspaceSettings::default().hover_previews;
        let mut next = app_in(folder.path());
        assert_ne!(
            next.workspace.settings().hover_previews,
            usual,
            "окно: {mood}"
        );
        let context = egui::Context::default();
        let texts = tests::run_frame(&context, &mut next, Vec::new(), 0.0);
        let is_told = |text: &String| text == crate::workspace::BROUGHT_BACK;
        assert!(texts.iter().any(is_told), "{texts:?}");
        // Пока перемена не в файле, записку берегут: до него может и не дойти.
        assert_eq!(notes_in(&folder), 1);
        next.workspace.flush();
        assert_eq!(notes_in(&folder), 0);
        let written = WorkspaceStore::at(settings_in(folder.path())).load();
        assert_ne!(written.contents.settings.hover_previews, usual);
    }
}

/// Сколько записок о несохранённых настройках ждёт следующего запуска.
fn notes_in(folder: &TempDir) -> usize {
    SafePlaces::within(folder.path()).notes(".settings").len()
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
    let last_settings = app.take_last_settings().unwrap();
    drop(app);
    let window_held = began.elapsed();
    assert!(window_held < Duration::from_secs(1), "{window_held:?}");

    last_settings.wait(&|| false);
    let whole = began.elapsed();
    assert!(whole < Duration::from_secs(6), "{whole:?}");
    drop(turn);
    let next = app_in(folder.path());
    assert_eq!(next.workspace.settings().noise.strength, 33);
}
