//! Готовый файл одной и той же работы: правку и экспорт делает человек в окне, программа в окне и программа у отдельной службы. Кадры и звук трёх файлов обязаны совпасть до бита.
//!
//! Файл пишет тот же помощник, что и в живой программе, и кодирует он видеоблоком: другого кодера у экспорта нет. Заказ обоих окон перехватывает подставной исполнитель, а
//! помощника по нему запускает проверка: окно стенда своей программы не имеет. У службы всё настоящее, от просьбы до переезда файла на место.
use super::{
    intents::{self, Intent},
    process::{self, PATIENCE, Served},
    stand::{Stage, Way},
    start::{LENGTH, Start},
};
use crate::export::{HELPER_FLAG, fake::told_to_helper};
use client::{Client, Entrance, Local, Settings};
use document::{
    project_file::{AtomicProjectWriter, save_document},
    test_support::TempDir,
};
use protocol::JobState;
use serde_json::json;
use std::{
    io::{BufRead as _, BufReader, Write as _},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Правка перед экспортом: в файл обязана попасть она, а не стартовый проект.
const EDIT: &Intent = intents::DIM;
/// Столько кадров в секунде стартового проекта.
const FRAMES_A_SECOND: f64 = 30.0;

/// Правит и просит видео в окне, а файл пишет помощник по тому заказу, который окно отдало.
fn by_the_window(way: Way, start: &Start, output: &Path) {
    let mut stage = Stage::new(way, start);
    assert_eq!(stage.perform(EDIT, start), None);
    let window = stage.window();
    window.app().gets_ready_to_export();
    if way == Way::Hand {
        window.click("Export");
        window.app().export_ui.set_output(output);
        window.settle();
        window.click("Export video");
    } else {
        let refused = stage.acts("export.video", json!({ "path": output }));
        assert_eq!(refused, None);
    }
    let window = stage.window();
    let until = Instant::now() + PATIENCE;
    while window.app().fake_exports.script().started.is_empty() {
        assert!(Instant::now() < until, "{way:?}: заказ не дошёл");
        std::thread::sleep(Duration::from_millis(5));
        window.settle();
    }
    let order = {
        let script = window.app().fake_exports.script();
        told_to_helper(&script.started[0], PATIENCE).unwrap()
    };
    written_by_helper(&order);
}

/// Отдаёт заказ помощнику и отвечает ему, как редактор: дописал — ставь на место.
fn written_by_helper(order: &str) {
    let home = TempDir::new("stand-helper");
    let mut command = process::command_on_a_card(home.path());
    command.arg(HELPER_FLAG);
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut helper = command.spawn().unwrap();
    let mut input = helper.stdin.take().unwrap();
    input.write_all(order.as_bytes()).unwrap();
    let mut said = Vec::new();
    for line in BufReader::new(helper.stdout.take().unwrap()).lines() {
        let line = line.unwrap();
        if line == "\"ready_to_place\"" {
            input.write_all(b"place\n").unwrap();
        }
        said.push(line);
    }
    let end = helper.wait().unwrap();
    assert!(end.success(), "{end}: {said:?}");
}

/// Правит и просит видео у отдельной службы без окна.
fn by_the_service(start: &Start, output: &Path) {
    let home = TempDir::new("stand-film-service");
    let file = home.file("intent.fcreator");
    save_document(&start.project, &file, &AtomicProjectWriter::new()).unwrap();
    let folder = output.parent().unwrap().to_str().unwrap();
    let (name, secret) = process::connector(home.path(), &["--folder", folder, "--export"]);
    let (served, address) = Served::start_on_a_card(home.path(), &file);
    let entrance = Entrance::knock(&name, &secret).unwrap();
    let settings = Settings {
        answer_within: PATIENCE,
        ..Settings::named("Helper").unwrap()
    };
    let client = Client::connect(Local::at(&address), entrance, settings).unwrap();
    assert_eq!((EDIT.program)(&mut &client, start), Ok(()));
    let job = client.export(json!({ "path": output })).unwrap();
    let done = client.wait_for_job(job, |_| ()).unwrap();
    assert!(matches!(done.state, JobState::Done { .. }), "{done:?}");
    drop(client);
    served.stop();
}

/// Читает готовый файл посторонней программой.
fn read(film: &Path, how: &[&str]) -> Vec<u8> {
    let mut command = Command::new("ffmpeg");
    command.args(["-v", "error", "-i"]).arg(film);
    let output = command.args(how).arg("-").output().unwrap();
    assert!(output.status.success(), "{film:?}: {output:?}");
    output.stdout
}

/// Отпечаток каждого раскодированного кадра и каждого куска звука.
fn prints(film: &Path) -> Vec<String> {
    let told = read(film, &["-map", "0", "-f", "framemd5"]);
    let told = String::from_utf8(told).unwrap();
    let rows = told.lines().filter(|row| !row.starts_with('#'));
    rows.map(str::to_owned).collect()
}

/// Трое могли бы согласиться и на пустом файле: в нём обязаны быть видимая картинка, слышный звук и все кадры.
fn is_a_film(film: &Path, prints: &[String]) {
    let pictures = prints.iter().filter(|row| row.starts_with("0,")).count();
    assert!(
        (pictures as f64 - LENGTH * FRAMES_A_SECOND).abs() <= 1.0,
        "кадров {pictures}"
    );
    assert!(prints.iter().any(|row| row.starts_with("1,")), "звука нет");
    let picture = ["-frames:v", "1", "-pix_fmt", "gray", "-f", "rawvideo"];
    // Темнее этого только поля и чёрный фон.
    let is_lit = |level: &u8| *level > 40;
    assert!(read(film, &picture).iter().any(is_lit), "кадр чёрный");
    let sound = ["-map", "0:a", "-f", "s16le"];
    assert!(read(film, &sound).iter().any(|byte| *byte != 0), "тишина");
}

#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn one_work_is_the_same_film_by_every_way() {
    let start = (EDIT.start)();
    let folder = TempDir::new("stand-films");
    let [hand, program, service] =
        ["hand", "program", "service"].map(|name| folder.file(&format!("{name}.mp4")));
    by_the_window(Way::Hand, &start, &hand);
    let expected = prints(&hand);
    is_a_film(&hand, &expected);
    by_the_window(Way::Program, &start, &program);
    by_the_service(&start, &service);
    for (way, film) in [("программа", program), ("служба", service)] {
        let prints = prints(&film);
        let differing = expected
            .iter()
            .zip(&prints)
            .position(|(one, other)| one != other);
        assert!(
            prints == expected,
            "{way}: записей {} против {}, первая разная: {differing:?}",
            prints.len(),
            expected.len()
        );
    }
}
