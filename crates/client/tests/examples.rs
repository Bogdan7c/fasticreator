//! Примеры — настоящие программы: их запускают отдельным процессом против настоящей двери.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use client::protocol::Right;
use common::{
    studio::{Exports, HEIGHT, Studio, WIDTH, export_one},
    *,
};
use std::{
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::TcpStream,
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    sync::Arc,
};

/// Примеры собираются вместе с проверками и лежат рядом с ними.
fn example(name: &str) -> Command {
    let own = std::env::current_exe().unwrap();
    let built = own.parent().and_then(|deps| deps.parent()).unwrap();
    let mut path: PathBuf = built.join("examples").join(name);
    // В Windows имя программы кончается на `.exe`.
    path.set_extension(std::env::consts::EXE_EXTENSION);
    assert!(
        path.exists(),
        "пример не собран: cargo build -p client --examples"
    );
    Command::new(path)
}

fn minimal(local: &channel::LocalDoor, name: &str) -> Output {
    let mut command = example("minimal");
    command.arg(name).arg(local.path());
    command.env("FASTICREATOR_SECRET", secret_of(name).reveal());
    command.output().unwrap()
}

/// Отдельная программа делает всё по порядку и ничего после себя не оставляет; права решает владелец, а не она.
#[test]
fn the_minimal_client_edits_hears_and_undoes() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    bench.connector("watcher", allow(&TO_EDIT[..2]));
    let local = bench.open_local();
    let (before, version) = (bench.markers(), bench.host.revision());
    let output = minimal(&local, "helper");
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stdout).unwrap();
    for words in [
        "edited: version",
        "heard: “Mark the beat”",
        "undone: version",
    ] {
        assert!(said.contains(words), "нет «{words}» в:\n{said}");
    }
    assert_eq!(bench.markers(), before);
    // Правка была и отмена была: версия ушла на две.
    assert_eq!(bench.host.revision().0, version.0 + 2);

    let output = minimal(&local, "watcher");
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(said.contains("not allowed to edit"), "{said}");
    let output = minimal(&local, "nobody");
    assert!(!output.status.success());
}

/// Кадр и звук ложатся в файлы, которые читает кто угодно, а экспорт доходит до конца.
#[test]
fn the_media_example_writes_a_frame_and_a_sound_and_waits_for_the_video() {
    let mut bench = Bench::with(Setting {
        resources: Arc::new(Studio::new()),
        actions: Arc::new(Exports),
        ..Setting::default()
    });
    let rights = [
        Right::ReadProject,
        Right::ReadFrames,
        Right::ReadSound,
        Right::Export,
    ];
    bench.connector("renderer", allow(&rights));
    let local = bench.open_local();
    let folder = std::env::temp_dir().join(format!("fcreator-media-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let host = bench.host.clone();
    let exporting = std::thread::spawn(move || export_one(&host));
    let mut command = example("media");
    command.arg("renderer").arg(&folder).arg(local.path());
    command.env("FASTICREATOR_SECRET", secret_of("renderer").reveal());
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    exporting.join().unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(said.contains("export: done"), "{said}");

    let own = Studio::new();
    let read = |name: &str| std::fs::read(folder.join(name)).unwrap();
    let picture = read("frame.ppm");
    let head = format!("P6\n{WIDTH} {HEIGHT}\n255\n");
    let points = picture.strip_prefix(head.as_bytes()).unwrap();
    let expected = own.pixels.chunks(4).flat_map(|point| &point[..3]);
    assert!(points.iter().eq(expected));
    let sound = read("sound.wav");
    let length = u32::from_le_bytes(sound[4..8].try_into().unwrap());
    assert_eq!(length as usize + 8, sound.len());
    let samples = sound[44..].as_chunks::<4>().0.iter();
    let samples = samples.map(|own| f32::from_le_bytes(*own));
    assert!(samples.eq(own.samples.iter().copied()));
    std::fs::remove_dir_all(&folder).unwrap();
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Стенд отдаёт одну страницу, и только этому компьютеру.
#[test]
fn the_page_server_gives_the_page_and_nothing_else() {
    let mut command = example("web_bench");
    let program = command
        .arg("0")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut running = Running(program.spawn().unwrap());
    let mut url = String::new();
    let said = running.0.stdout.take().unwrap();
    BufReader::new(said).read_line(&mut url).unwrap();
    let address = url.trim().strip_prefix("http://").unwrap();
    assert!(address.starts_with("127.0.0.1:"), "{address}");
    let get = |path: &str| {
        let mut socket = TcpStream::connect(address).unwrap();
        socket.set_read_timeout(Some(PATIENCE)).unwrap();
        write!(socket, "GET {path} HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
        let mut answer = String::new();
        socket.read_to_string(&mut answer).unwrap();
        answer
    };
    let page = get("/");
    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(page.contains("Content-Security-Policy: default-src 'none'"));
    assert!(page.contains("<title>Fasticreator web bench</title>"));
    assert!(get("/etc/passwd").starts_with("HTTP/1.1 404"));
}
