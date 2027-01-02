//! Три намерения через настоящий отдельный процесс `--serve`: файл проекта, который он оставил после сигнала, байт в байт тот
//! же, что сохранила рука в окне. Заявленное различие одно: ветка, заведённая программой, помнит, кто её завёл (`made_by`), а
//! заведённая хозяином в окне — нет.
//!
//! Программу берут рядом с проверкой; старую или собранную не для проверок стенд не берёт ([`engine::test_program`]).
use super::{
    intents::{self, Intent},
    stand,
    start::Start,
    without_marks,
};
use client::{Client, Entrance, Local, Settings};
use document::{
    model::identity::{ProjectId, ProjectIdentity},
    project_file::{AtomicProjectWriter, ProjectRecord, save_document},
    test_support::TempDir,
};
use std::{
    io::{BufRead as _, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

pub(super) const PATIENCE: Duration = Duration::from_secs(60);

fn program() -> PathBuf {
    let own = std::env::current_exe().unwrap();
    let built = own.parent().and_then(Path::parent).unwrap();
    let tree = Path::new(env!("CARGO_MANIFEST_DIR"));
    engine::test_program::editor(built.join("fasticreator"), tree)
}

/// Команда программы с личными папками внутри `home`: настроек и подключений человека она не видит.
fn command_at(home: &Path) -> Command {
    let mut command = Command::new(program());
    engine::test_program::lives_in(&mut command, home);
    command.env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY");
    // Эти намерения кадров не просят: видеокарта службе не нужна.
    command.env("VK_DRIVER_FILES", home.join("no-such-driver.json"));
    command
}

/// То же, но с видеокартой: той, которую назвали прогону, или настоящей.
pub(super) fn command_on_a_card(home: &Path) -> Command {
    let mut command = command_at(home);
    match std::env::var_os("VK_DRIVER_FILES") {
        Some(chosen) => command.env("VK_DRIVER_FILES", chosen),
        None => command.env_remove("VK_DRIVER_FILES"),
    };
    command
}

/// Запущенная служба. Упала проверка — процесса после неё не остаётся.
pub(super) struct Served(Option<Child>);

impl Drop for Served {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Served {
    /// Открывает проект и отдаёт адрес своего канала.
    pub(super) fn start(home: &Path, project: &Path) -> (Self, String) {
        Self::started(command_at(home), project)
    }

    pub(super) fn start_on_a_card(home: &Path, project: &Path) -> (Self, String) {
        Self::started(command_on_a_card(home), project)
    }

    fn started(mut command: Command, project: &Path) -> (Self, String) {
        command.arg("--serve").arg(project);
        command.stdin(Stdio::null());
        command.stdout(Stdio::piped()).stderr(Stdio::inherit());
        let mut child = command.spawn().unwrap();
        let mut said = BufReader::new(child.stdout.take().unwrap());
        let mut address = String::new();
        said.read_line(&mut address).unwrap();
        let served = Self(Some(child));
        assert!(!address.trim().is_empty(), "служба не открыла канал");
        (served, address.trim().to_owned())
    }

    /// Просит закончить, как это делает система: при этом служба дописывает работу в файл.
    pub(super) fn stop(mut self) {
        let child = self.0.as_mut().unwrap();
        let pid = rustix::process::Pid::from_child(child);
        rustix::process::kill_process(pid, rustix::process::Signal::TERM).unwrap();
        let until = Instant::now() + PATIENCE;
        while child.try_wait().unwrap().is_none() {
            assert!(Instant::now() < until, "служба не закончила");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            child.wait().unwrap().success(),
            "служба закончила с ошибкой"
        );
        self.0 = None;
    }
}

/// Подключение с правом править, заведённое так, как это делает человек. `more` — ключи с тем, что ему можно сверх правки.
pub(super) fn connector(home: &Path, more: &[&str]) -> (String, String) {
    let mut command = command_at(home);
    command.args(["--connectors", "add", "Helper", "--level", "edit"]);
    command.args(more);
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stdout).unwrap();
    let line = |start: &str| {
        let mut lines = said.lines();
        let line = lines.find_map(|line| line.strip_prefix(start));
        line.unwrap().trim().to_owned()
    };
    (line("connector:"), line("secret:"))
}

/// Что осталось в файле после службы, исполнившей намерение. Авторство её веток убрано: у руки его нет.
fn left_by_the_service(intent: &Intent, start: &Start, from: &[u8]) -> Vec<u8> {
    let home = TempDir::new("stand-process");
    let file = home.file("intent.fcreator");
    std::fs::write(&file, from).unwrap();
    let (name, secret) = connector(home.path(), &[]);
    let (served, address) = Served::start(home.path(), &file);
    let entrance = Entrance::knock(&name, &secret).unwrap();
    let settings = Settings {
        answer_within: PATIENCE,
        ..Settings::named("Helper").unwrap()
    };
    let client = Client::connect(Local::at(&address), entrance, settings).unwrap();
    let done = (intent.program)(&mut &client, start);
    match intent.ends {
        intents::Ends::Refused(reason) => assert_eq!(done, Err(reason.to_owned())),
        _ => assert_eq!(done, Ok(())),
    }
    drop(client);
    served.stop();
    let left = String::from_utf8(std::fs::read(file).unwrap()).unwrap();
    let author = format!(",\n        \"made_by\": \"{name}\"");
    left.replace(&author, "").into_bytes()
}

fn one_file_by_hand_and_by_the_service(intent: &Intent) {
    let start = (intent.start)();
    // Файл один на двоих и уже с личностью: проект без неё каждый открывший называет по-своему.
    let folder = TempDir::new("stand-from");
    let file = folder.file("intent.fcreator");
    let identity = ProjectIdentity::new(ProjectId::from_random(1));
    let record = ProjectRecord::of_project(&start.project, Some(identity));
    save_document(record, &file, &AtomicProjectWriter::new()).unwrap();
    let from = std::fs::read(file).unwrap();
    let by_hand = stand::saved_by_hand(intent, &start, &from);
    let by_service = left_by_the_service(intent, &start, &from);
    // Сообщение короткое: разницу смотрят по словам, а не по тысяче байт.
    let words_of = |file: Vec<u8>| without_marks(&String::from_utf8(file).unwrap());
    let (hand, service) = (words_of(by_hand), words_of(by_service));
    let differing = hand
        .lines()
        .zip(service.lines())
        .enumerate()
        .find(|(_, (one, other))| one != other);
    assert!(
        hand == service,
        "{}: файлы разошлись ({} и {} байт), первая разная строка: {differing:?}",
        intent.name,
        hand.len(),
        service.len()
    );
}

#[test]
fn a_clip_edit_leaves_the_same_file_by_a_separate_service() {
    one_file_by_hand_and_by_the_service(intents::DIM);
}

#[test]
fn an_accepted_branch_leaves_the_same_file_by_a_separate_service() {
    one_file_by_hand_and_by_the_service(intents::ACCEPT);
}

#[test]
fn a_refusal_leaves_the_same_file_by_a_separate_service() {
    one_file_by_hand_and_by_the_service(intents::LOCKED);
}
