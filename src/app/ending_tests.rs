//! Окно закрывает система. Здесь это настоящий отдельный процесс, и сигнал ему шлёт настоящая система; нет у него только экрана:
//! кадров никто не заказывает, как у свёрнутого окна. Смотрят на файлы, которые после процесса остались.
use super::*;
use crate::{
    editor::EditorCommand,
    ending::Stop,
    model::time::Time,
    project_file::{load_document, save_document},
    session::project::ProjectHome,
    test_support::TempDir,
    ui::confirm::CopyAnswer,
    workspace::WorkspaceStore,
};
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

fn app_in(folder: &Path) -> EditorApp {
    let store = WorkspaceStore::at(folder.join("workspace.toml"));
    let document = Fixture::default_fixture().into_project();
    let services = EngineServices::for_tests();
    let app = EditorApp::build(AppConfig::default(), document, store, services).unwrap();
    app.last_work.keep_copies_in(Aside::within(folder));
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
    app.workspace.toggle_hover_previews();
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
    app.end_by_system();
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
    Aside::within(folder.path()).untold()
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
        let layout = AppConfig::default().layout;
        let settings = WorkspaceStore::at(folder.file("workspace.toml")).load(&layout);
        let usual = crate::workspace::WorkspaceSettings::from_layout(&layout);
        assert_ne!(
            settings.into_settings().hover_previews,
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
    let aside = Aside::within(folder.path());
    next.look_for_copies(&aside);
    let context = egui::Context::default();
    let draw = |app: &mut EditorApp, time| tests::run_frame(&context, app, Vec::new(), time);
    draw(&mut next, 0.0);
    let texts = draw(&mut next, 0.1);
    let shown = |text: &str| texts.iter().any(|shown| shown == text);
    assert!(shown(notices::KEPT_COPY_TITLE), "{texts:?}");
    assert!(shown("Open") && shown("Show in folder"));
    next.answer_copy_question(CopyAnswer::Open);
    assert_eq!(next.document().markers().len(), 3);
    assert_eq!(next.save.location(), Some(&**copy));
    assert!(aside.untold().is_empty(), "второй раз не спросят");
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
        ["film.fcreator"],
        "замок отпущен, настройки писать было некому"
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
    next.end_by_system();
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
    second.save.open_file(film.clone(), &mut second.save_events);
    second.flush_save_events();
    mark(&mut second, 1.0);
    second.end_by_system();
    assert_eq!(markers_in(&film), 0);
    assert_eq!(markers_in(&copies_in(&other)[0]), 1);
    editor.send(Signal::TERM);
    assert!(editor.ended().success());
    assert_eq!(markers_in(&film), 3);
}
