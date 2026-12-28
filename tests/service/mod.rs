//! Машина, на которой запускают службу без окна: свои личные папки, свои коннекторы, настоящий отдельный процесс.
//!
//! Настройки и коннекторы человека проверки не видят и не трогают.
#![allow(dead_code)]

use client::{
    Client, Entrance, Error, Local, Settings,
    protocol::{Place, Receipt, VariantId},
};
use document::{
    model::fixtures::{Fixture, FixtureId},
    project_file::{AtomicProjectWriter, load_document, save_document},
    test_support::TempDir,
};
use serde_json::json;
use std::{
    io::{BufRead as _, BufReader},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Output, Stdio},
    time::{Duration, Instant},
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// Машина, на которой службу запускают впервые.
pub struct Machine(pub TempDir);

impl Machine {
    pub fn new(name: &str) -> Self {
        Self(TempDir::new(name))
    }

    pub fn command(&self) -> Command {
        command_at(self.0.path())
    }

    /// Проект с тремя дорожками и без единой метки.
    pub fn film(&self) -> PathBuf {
        let path = self.0.file("film.fcreator");
        let film = Fixture::load(FixtureId::MixedMedia).into_project();
        save_document(&film, &path, &AtomicProjectWriter::new()).unwrap();
        path
    }

    /// Заводит коннектор так, как это сделал бы человек, и отдаёт его имя и секрет.
    pub fn connector(&self, options: &[&str]) -> (String, String) {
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

    /// Служба с одним локальным каналом.
    pub fn serve(&self, project: Option<&Path>) -> Service {
        self.serve_through(1, project)
    }

    /// Включает веб-канал на любом свободном порту.
    pub fn let_the_web_in(&self) {
        self.write_settings("[door]\nweb = true\nweb_port = 0\n");
    }

    pub fn write_settings(&self, sections: &str) {
        let folder = self.0.file("config/fasticreator");
        std::fs::create_dir_all(&folder).unwrap();
        let text = format!("version = 2\n{sections}");
        std::fs::write(folder.join("workspace.toml"), text).unwrap();
    }

    /// `channels` — сколько каналов обязано открыться: адрес каждого служба говорит отдельной строкой.
    pub fn serve_through(&self, channels: usize, project: Option<&Path>) -> Service {
        let mut command = self.command();
        command.arg("--serve").args(project);
        command.stdin(Stdio::null());
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut program = command.spawn().unwrap();
        let mut said = BufReader::new(program.stdout.take().unwrap());
        let mut addresses = Vec::new();
        for _ in 0..channels {
            let mut address = String::new();
            said.read_line(&mut address).unwrap();
            if address.is_empty() {
                panic!("служба не открыла канал: {:?}", ended(program));
            }
            addresses.push(address.trim().to_owned());
        }
        Service {
            program: Some(program),
            address: PathBuf::from(addresses.remove(0)),
            web: addresses.pop(),
            _said: said,
        }
    }

    /// Все байты, которые программы оставили в личных папках.
    pub fn everything_kept(&self) -> Vec<(PathBuf, Vec<u8>)> {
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

pub fn command_at(home: &Path) -> Command {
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

pub fn run(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Запущенная служба. Упала проверка — процесса после неё не остаётся.
pub struct Service {
    program: Option<Child>,
    pub address: PathBuf,
    /// Адрес веб-канала, если он включён.
    pub web: Option<String>,
    _said: BufReader<ChildStdout>,
}

impl Service {
    pub fn connect(&self, (connector, secret): &(String, String)) -> Result<Client, Error> {
        let entrance = Entrance::knock(connector, secret).unwrap();
        Client::connect(Local::at(&self.address), entrance, settings())
    }

    /// Просит закончить, как это делает система, и ждёт конца.
    pub fn stop(mut self) -> Output {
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

pub fn ended(mut program: Child) -> Output {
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

pub fn settings() -> Settings {
    Settings {
        answer_within: PATIENCE,
        reconnect_for: Duration::ZERO,
        ..Settings::named("Helper").unwrap()
    }
}

pub fn mark(client: &Client, at: &str) -> Result<Receipt, Error> {
    let revision = client.situation()?.revision;
    let edit = client.edit(Place::root(VariantId(1)), revision);
    edit.command("marker.add", json!({ "at": at })).send()
}

pub fn markers_in(path: &Path) -> usize {
    load_document(path).unwrap().document.markers().len()
}

pub fn wait(what: &str, mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !ready() {
        assert!(Instant::now() < until, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
