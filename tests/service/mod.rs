//! Машина, на которой запускают службу без окна: свои личные папки, свои коннекторы, настоящий отдельный процесс.
//!
//! Настройки и коннекторы человека проверки не видят и не трогают.
#![allow(dead_code)]
#[cfg(unix)]
pub mod dialogs;

use client::{
    Client, Entrance, Error, Local, Settings,
    protocol::{Place, Receipt, VariantId},
};
use document::{
    model::{
        clip_style::ClipStyle,
        fixtures::{Fixture, FixtureId},
        knowledge::Knowledge,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        physics::{Physics, PhysicsRole},
        project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed, TrackKind},
        shape::{Shape, ShapeKind, ShapeKnob},
        time::{Time, TimeRange},
    },
    project_file::{AtomicProjectWriter, load_document, save_document},
    test_support::{DirectEdits as _, TempDir},
};
use media_engine::test_support::media;
use property::KnobValue;
use serde_json::json;
use std::{
    io::{BufRead as _, BufReader},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Output, Stdio},
    time::{Duration, Instant},
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// Машина, на которой службу запускают впервые.
pub struct Machine(
    pub TempDir,
    /// Где лежат сокеты, если дом для них слишком глубоко: путь к сокету система берёт не длиннее сотни байт.
    Option<TempDir>,
);

impl Machine {
    pub fn new(name: &str) -> Self {
        Self(TempDir::new(name), None)
    }

    /// То же, а дом лежит на диске. Временная папка системы часто живёт в памяти, и копию в ней программа сбережённой не считает.
    pub fn on_disk(name: &str) -> Self {
        Self(TempDir::on_disk(name), Some(TempDir::new("sockets")))
    }

    pub fn command(&self) -> Command {
        let mut command = command_at(self.0.path());
        if let Some(sockets) = &self.1 {
            command.env("XDG_RUNTIME_DIR", sockets.path());
        }
        command
    }

    /// Проект с тремя дорожками и без единой метки.
    pub fn film(&self) -> PathBuf {
        let path = self.0.file("film.fcreator");
        let film = Fixture::load(FixtureId::MixedMedia).into_project();
        save_document(&film, &path, &AtomicProjectWriter::new()).unwrap();
        path
    }

    /// Две секунды: белый прямоугольник посередине кадра и ровный тон под ним. Видеофайла в монтаже нет, поэтому рисует его
    /// любая видеокарта.
    pub fn film_with_a_tone(&self) -> PathBuf {
        let tone = media(
            "serve-tone.wav",
            "-f lavfi -i sine=frequency=440:duration=2:sample_rate=48000 -c:a pcm_s16le",
        );
        let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(2.0).unwrap()).unwrap();
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Text, "T1");
        let shape = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
        project.add_clip(track, shape).unwrap();
        let streams = MediaStreams::only(MediaKind::Audio);
        let source = MediaSourceSpec::new("tone.wav", streams, range.end())
            .with_path(tone.to_str().unwrap());
        let source = project.add_source(source).unwrap();
        let sound = ClipSpec::media("tone.wav", source, range, Time::ZERO, Speed::NORMAL)
            .with_stream(MediaKind::Audio);
        let below = MediaPlace::NewTrack(NewTrackPlace::Bottom);
        project.insert_media(sound, below).unwrap();
        let path = self.0.file("tone.fcreator");
        save_document(&project, &path, &AtomicProjectWriter::new()).unwrap();
        path
    }

    /// Две секунды: ящик падает на пол, а пол — препятствие. Файлов в монтаже нет.
    pub fn film_with_a_fall(&self) -> PathBuf {
        let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(2.0).unwrap()).unwrap();
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Text, "T1");
        let below = project.add_track(TrackKind::Text, "T2");
        for (track, role, place, width) in [
            (track, PhysicsRole::Solid, -200.0, 100.0),
            (below, PhysicsRole::Obstacle, 300.0, 800.0),
        ] {
            let mut shape = Shape::new(ShapeKind::Rectangle);
            shape.set_constant(ShapeKnob::Width.id(), &KnobValue::Number(width));
            let clip = ClipSpec::shape(shape, range).with_physics(Physics::new(role));
            let clip = project.add_clip(track, clip).unwrap();
            let mut style = ClipStyle::default();
            style.pos_y = place;
            project
                .set_clip_style(clip, style, &Knowledge::default())
                .unwrap();
        }
        let path = self.0.file("fall.fcreator");
        save_document(&project, &path, &AtomicProjectWriter::new()).unwrap();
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

    /// Служба, которой видна видеокарта этого компьютера, с одним локальным каналом.
    pub fn serve_on_a_card(&self, project: Option<&Path>) -> Service {
        let mut command = self.command();
        match std::env::var_os("VK_DRIVER_FILES") {
            Some(chosen) => command.env("VK_DRIVER_FILES", chosen),
            None => command.env_remove("VK_DRIVER_FILES"),
        };
        Self::started(command, 1, project)
    }

    /// Служба, для которой сеть — это вот этот адрес на этом компьютере. Наружу она не выйдет.
    pub fn serve_behind(&self, proxy: SocketAddr, project: &Path) -> Service {
        let mut command = self.command();
        command.env("ALL_PROXY", format!("http://{proxy}"));
        command.env_remove("NO_PROXY").env_remove("no_proxy");
        Self::started(command, 1, Some(project))
    }

    /// `channels` — сколько каналов обязано открыться: адрес каждого служба говорит отдельной строкой.
    pub fn serve_through(&self, channels: usize, project: Option<&Path>) -> Service {
        Self::started(self.command(), channels, project)
    }

    fn started(mut command: Command, channels: usize, project: Option<&Path>) -> Service {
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
    let program = env!("CARGO_BIN_EXE_fasticreator").into();
    let tree = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut command = Command::new(engine::test_program::editor(program, tree));
    engine::test_program::lives_in(&mut command, home);
    // Рабочего стола службе не нужно, а видеокарту открывает только просьба о кадре, звуке или видео.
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

    /// Номер процесса.
    pub fn id(&self) -> u32 {
        self.program.as_ref().unwrap().id()
    }

    /// Убивает на месте: проститься служба не успеет.
    pub fn kill(mut self) {
        let mut program = self.program.take().unwrap();
        program.kill().unwrap();
        program.wait().unwrap();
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

/// Копии работы, которые служба положила в стороне.
pub fn copies_of(machine: &Machine) -> Vec<PathBuf> {
    let folder = machine.0.file("data/fasticreator/Unsaved projects");
    let entries = std::fs::read_dir(folder).into_iter().flatten();
    let files = entries.map(|entry| entry.unwrap().path());
    // Рядом с каждой лежит отметка для окна.
    files
        .filter(|file| {
            file.extension()
                .is_some_and(|extension| extension == "fcreator")
        })
        .collect()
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
