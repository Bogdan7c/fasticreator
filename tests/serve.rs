//! Служба без окна — настоящим отдельным процессом: чужая программа работает с ней по локальному каналу и через stdin, а
//! работа переживает SIGTERM, закрытый stdin и обрыв посреди правки.
//!
//! У каждой проверки свои личные папки: настройки и коннекторы человека она не видит и не трогает.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use client::{
    Client, Entrance, Error, Launch, Local, News, Settings,
    protocol::{EventBody, Place, Receipt, Right, Topic, VariantId},
};
use document::{
    model::fixtures::{Fixture, FixtureId},
    project_file::{AtomicProjectWriter, load_document, save_document},
    test_support::TempDir,
};
use serde_json::json;
use std::{
    io::{BufRead as _, BufReader, Read as _},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Машина, на которой службу запускают впервые.
struct Machine(TempDir);

impl Machine {
    fn new(name: &str) -> Self {
        Self(TempDir::new(name))
    }

    fn command(&self) -> Command {
        command_at(self.0.path())
    }

    /// Проект с тремя дорожками и без единой метки.
    fn film(&self) -> PathBuf {
        let path = self.0.file("film.fcreator");
        let film = Fixture::load(FixtureId::MixedMedia).into_project();
        save_document(&film, &path, &AtomicProjectWriter::new()).unwrap();
        path
    }

    /// Заводит коннектор так, как это сделал бы человек, и отдаёт его имя и секрет.
    fn connector(&self, options: &[&str]) -> (String, String) {
        let mut command = self.command();
        let made = run(command
            .args(["--connectors", "add", "Helper"])
            .args(options));
        let line = |start: &str| {
            let mut lines = made.lines();
            let line = lines.find_map(|line| line.strip_prefix(start));
            line.unwrap().trim().to_owned()
        };
        (line("connector:"), line("secret:"))
    }

    fn serve(&self, project: Option<&Path>) -> Service {
        let mut command = self.command();
        command.arg("--serve").args(project);
        command.stdin(Stdio::null());
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut program = command.spawn().unwrap();
        let mut said = BufReader::new(program.stdout.take().unwrap());
        let mut address = String::new();
        said.read_line(&mut address).unwrap();
        if address.is_empty() {
            panic!("служба не открыла канал: {:?}", ended(program));
        }
        Service {
            program: Some(program),
            address: PathBuf::from(address.trim()),
        }
    }

    /// Все байты, которые программы оставили в личных папках.
    fn everything_kept(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let (mut folders, mut files) = (vec![self.0.path().to_owned()], Vec::new());
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let entry = entry.unwrap();
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    folders.push(entry.path());
                } else if kind.is_file() {
                    files.push((entry.path(), std::fs::read(entry.path()).unwrap()));
                }
            }
        }
        files
    }
}

fn command_at(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fasticreator"));
    command.env("HOME", home).env_remove("TMPDIR");
    for (variable, folder) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_RUNTIME_DIR", "run"),
    ] {
        command.env(variable, home.join(folder));
    }
    // Ни рабочего стола, ни видеокарты службе не нужно.
    command.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
    command.env("VK_DRIVER_FILES", home.join("no-such-driver.json"));
    command
}

fn run(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Запущенная служба. Упала проверка — процесса после неё не остаётся.
struct Service {
    program: Option<Child>,
    address: PathBuf,
}

impl Service {
    fn connect(&self, (connector, secret): &(String, String)) -> Result<Client, Error> {
        let entrance = Entrance::knock(connector, secret).unwrap();
        Client::connect(Local::at(&self.address), entrance, settings())
    }

    /// Просит закончить, как это делает система, и ждёт конца.
    fn stop(mut self) -> Output {
        let program = self.program.take().unwrap();
        let pid = rustix::process::Pid::from_child(&program);
        rustix::process::kill_process(pid, rustix::process::Signal::TERM).unwrap();
        ended(program)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if let Some(mut program) = self.program.take() {
            let _ = program.kill();
            let _ = program.wait();
        }
    }
}

fn ended(mut program: Child) -> Output {
    let until = Instant::now() + PATIENCE;
    while program.try_wait().unwrap().is_none() {
        if Instant::now() > until {
            let _ = program.kill();
            panic!("служба не закончила: {:?}", program.wait_with_output());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    program.wait_with_output().unwrap()
}

fn settings() -> Settings {
    Settings {
        answer_within: PATIENCE,
        reconnect_for: Duration::ZERO,
        ..Settings::named("Helper").unwrap()
    }
}

fn mark(client: &Client, at: &str) -> Result<Receipt, Error> {
    let revision = client.situation()?.revision;
    let edit = client.edit(Place::root(VariantId(1)), revision);
    edit.command("marker.add", json!({ "at": at })).send()
}

fn markers_in(path: &Path) -> usize {
    load_document(path).unwrap().document.markers().len()
}

/// Две программы правят один проект рядом: каждая слышит другую и отменяет только своё.
#[test]
fn two_programs_work_on_one_project_and_the_file_keeps_it() {
    let machine = Machine::new("serve-two");
    let film = machine.film();
    let before = markers_in(&film);
    let one = machine.connector(&["--level", "edit"]);
    let two = machine.connector(&["--level", "edit"]);
    let service = machine.serve(Some(&film));
    let (ann, bob) = (
        service.connect(&one).unwrap(),
        service.connect(&two).unwrap(),
    );
    bob.subscribe(&[Topic::Document]).unwrap();
    let done = mark(&ann, "1s").unwrap();
    let heard = loop {
        let news = bob.next_news(PATIENCE).unwrap();
        let Some(News::Event(event)) = news else {
            panic!("ждали события: {news:?}");
        };
        if let EventBody::Edited { revision, .. } = event.body {
            break (event.client, revision);
        }
    };
    assert_eq!(heard, (Some(ann.id()), done.revision));
    mark(&bob, "2s").unwrap();
    let revision = ann.situation().unwrap().revision;
    ann.undo(VariantId(1), revision).unwrap();
    bob.act("project.save", json!({})).unwrap();
    assert_eq!(
        markers_in(&film),
        before + 1,
        "осталась метка второй программы"
    );

    // Кадров и экспорта здесь нет, и сказано это причиной.
    let export = ann.act("export.video", json!({})).unwrap_err();
    assert_eq!(export.reason(), Some("engine.not_available_here"));
    let frame = ann.lease("frame", json!({}), Place::root(VariantId(1)));
    assert!(
        matches!(frame, Err(Error::Refused(_))),
        "кадр посчитать некому"
    );

    // То, чего нет в файле, служба запишет сама, когда её попросят закончить.
    mark(&ann, "3s").unwrap();
    let output = service.stop();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(markers_in(&film), before + 2);
}

/// Работа, для которой файла так и не назвали, тоже не пропадает, и служба говорит, где она.
#[test]
fn unnamed_work_is_kept_aside() {
    let machine = Machine::new("serve-unnamed");
    let helper = machine.connector(&["--level", "edit"]);
    // Без единой правки записывать нечего.
    let output = machine.serve(None).stop();
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    let save = client.act("project.save", json!({})).unwrap_err();
    assert_eq!(save.reason(), Some("project.not_named"));
    mark(&client, "1s").unwrap();
    let output = service.stop();
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    let kept = said.trim().rsplit(" in ").next().unwrap();
    load_document(Path::new(kept)).unwrap();
    assert!(Path::new(kept).starts_with(machine.0.path()));
}

/// Программа запустила службу сама и говорит с ней через stdin и stdout: секрета не нужно, прав столько, сколько она
/// назвала при запуске, а закрытый stdin кончает службу и сохраняет проект.
#[test]
fn a_program_that_started_the_service_talks_through_its_streams() {
    let machine = Machine::new("serve-stdin");
    let film = machine.film();
    let before = markers_in(&film);
    let launch = |level: &'static str| {
        let (home, film) = (machine.0.path().to_owned(), film.clone());
        let launch = Launch::new(move || {
            let mut command = command_at(&home);
            command.arg("--serve").arg(&film);
            command.args(["--stdin", "--level", level]);
            command
        });
        Client::connect(launch, Entrance::Vouched, settings()).unwrap()
    };
    let client = launch("edit");
    mark(&client, "1s").unwrap();
    assert_eq!(markers_in(&film), before, "в файле правки ещё нет");
    client.close();
    let until = Instant::now() + PATIENCE;
    while markers_in(&film) == before {
        assert!(Instant::now() < until, "закрытый stdin не сохранил проект");
        std::thread::sleep(Duration::from_millis(5));
    }
    let watcher = launch("watch");
    let refused = mark(&watcher, "2s").unwrap_err();
    let missing = refused.refusal().unwrap().missing_right;
    assert_eq!(missing, Some(Right::EditDirectly));
}

/// Говорят со службой, которую запустили через stdin, и просят её закончить сигналом: ждать закрытия stdin она не станет.
#[test]
fn a_signal_ends_a_service_that_reads_its_stdin() {
    let machine = Machine::new("serve-signal");
    let film = machine.film();
    let mut command = machine.command();
    command.arg("--serve").arg(&film).arg("--stdin");
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut program = command.stderr(Stdio::piped()).spawn().unwrap();
    let mut said = program.stdout.take().unwrap();
    // Первая строка — отказ на то, что приветствием не было: служба уже слушает и сигналы, и stdin.
    std::io::Write::write_all(program.stdin.as_mut().unwrap(), b"{}\n").unwrap();
    let mut first = [0; 1];
    said.read_exact(&mut first).unwrap();
    let pid = rustix::process::Pid::from_child(&program);
    rustix::process::kill_process(pid, rustix::process::Signal::TERM).unwrap();
    let stdin = program.stdin.take();
    let output = ended(program);
    drop(stdin);
    assert!(output.status.success(), "{output:?}");
}

/// Секрета нет нигде, кроме ответа, в котором его показали: ни в файле коннекторов, ни в журнале на диске, ни в том, что
/// служба сказала.
#[test]
fn the_secret_leaves_no_trace() {
    let machine = Machine::new("serve-secret");
    let film = machine.film();
    // Журнал пишет на диск всё, что умеет.
    let config = machine.0.file("config/fasticreator");
    std::fs::create_dir_all(&config).unwrap();
    let everything = "version = 2\n[black_box.disk]\nenabled = true\n";
    std::fs::write(config.join("workspace.toml"), everything).unwrap();
    let helper = machine.connector(&["--level", "edit"]);
    let service = machine.serve(Some(&film));
    let wrong = format!("{}-but-wrong", helper.1);
    let refused = service.connect(&(helper.0.clone(), wrong));
    let shown = format!("{:?}", refused.err().unwrap());
    let client = service.connect(&helper).unwrap();
    mark(&client, "1s").unwrap();
    client.act("project.save", json!({})).unwrap();
    let output = service.stop();
    let secret = helper.1.as_bytes();
    let has_secret = |bytes: &[u8]| bytes.windows(secret.len()).any(|part| part == secret);
    assert!(!has_secret(shown.as_bytes()));
    assert!(!has_secret(&output.stdout) && !has_secret(&output.stderr));
    let kept = machine.everything_kept();
    let journal = |path: &Path| path.to_string_lossy().contains("diagnostics");
    assert!(
        kept.iter()
            .any(|(path, bytes)| journal(path) && !bytes.is_empty()),
        "журнала на диске нет, и проверка ничего не проверила"
    );
    assert!(
        kept.iter()
            .any(|(path, _)| path.ends_with("connectors.json"))
    );
    for (path, bytes) in kept {
        assert!(!has_secret(&bytes), "секрет лежит в {}", path.display());
    }
}

/// Список коннекторов ведут из командной строки: завели, отключили, вернули, убрали.
#[test]
fn connectors_are_managed_without_a_window() {
    let machine = Machine::new("serve-connectors");
    let list = || run(machine.command().arg("--connectors"));
    assert!(list().contains("Nobody may connect"));
    let (id, _) = machine.connector(&["--for", "agent", "--page", "http://localhost:5173"]);
    let line = list();
    for words in [&*id, "Helper", "agent", "suggest", "http://localhost:5173"] {
        assert!(line.contains(words), "нет «{words}» в: {line}");
    }
    run(machine.command().args(["--connectors", "off", &id]));
    assert!(list().contains("disconnected"));
    run(machine.command().args(["--connectors", "on", &id]));
    assert!(!list().contains("disconnected"));
    let secret = run(machine.command().args(["--connectors", "secret", &id]));
    assert!(secret.starts_with("secret: fcreator_"));
    run(machine.command().args(["--connectors", "remove", &id]));
    assert!(list().contains("Nobody may connect"));
    // Непонятная просьба — отказ с подсказкой, а не догадка.
    let mut wrong = machine.command();
    let wrong = wrong.args(["--connectors", "add", "X", "--level", "god"]);
    let output = wrong.output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("watch, suggest, edit")
    );
    assert!(list().contains("Nobody may connect"));
}
