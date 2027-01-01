//! Чёрный ящик службы глазами чужой программы: кадр снят изнутри, отчёт записан и проверен — всё отдельными процессами.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client, Error,
    protocol::{JobState, Place, Value, VariantId},
};
use document::project_file::load_document;
use serde_json::json;
use service::*;
use std::{
    fs,
    path::Path,
    process::Output,
    time::{Duration, Instant},
};

fn main_montage() -> Place {
    Place::root(VariantId(1))
}

fn read(client: &Client, query: &str, input: Value) -> Result<Value, Error> {
    let page = client.pages(query, input, main_montage()).next().unwrap();
    page.map(|page| page.items)
}

fn frame(client: &Client) {
    let size = json!({ "width": 320, "height": 180 });
    let input = json!({ "at": "1s", "within": size });
    client.picture(input, main_montage()).unwrap();
}

/// Без ожидания того, что будет после беды: проверке хватает того, что было.
const QUICK: &str = "[black_box.memory.levels]\neverywhere = \"telemetry\"\n[black_box.triggers]\nafter_ms = 0\n[black_box.captures]\nafter_frames = 1\n";

fn checked(machine: &Machine, folder: &Path) -> (Option<i32>, String) {
    let mut command = machine.command();
    let output: Output = command.arg("--check-report").arg(folder).output().unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.code(), String::from_utf8(text).unwrap())
}

#[test]
fn a_program_captures_a_frame_from_inside_a_service() {
    let machine = Machine::new("serve-captures");
    machine.write_settings(QUICK);
    let film = machine.film_with_a_tone();
    // Заказ съёмки меняет ход вычислений: кроме чтения нутра на него нужно инженерное право.
    let doctor = machine.connector(&["--level", "edit", "--diagnostics", "--engineering"]);
    let stranger = machine.connector(&["--level", "edit"]);
    let service = machine.serve_on_a_card(Some(&film));
    let client = service.connect(&doctor).unwrap();
    frame(&client);
    // Служба уже нарисовала кадр, но снимков в нём нет: о них никто не просил.
    let taken = client.act("diagnostics.capture", json!({})).unwrap();
    let incident = json!({ "incident": taken["incident"] });
    frame(&client);
    let mut pieces = Vec::new();
    wait("снимки", || {
        let listed = read(&client, "diagnostics.captures", incident.clone()).unwrap();
        pieces = listed["pieces"].as_array().unwrap().clone();
        listed["status"]["taking"] == 0 && !pieces.is_empty()
    });
    let at = pieces.iter().position(|own| own["point"] == "frame");
    let input = json!({ "incident": taken["incident"], "piece": at.unwrap() });
    let picture = "diagnostics.captured_picture";
    let lease = client
        .lease(picture, input.clone(), main_montage())
        .unwrap();
    let layout = &pieces[at.unwrap()]["layout"];
    let [width, height] = ["width", "height"].map(|own| layout[own].as_u64().unwrap());
    let bytes = lease.bytes().unwrap();
    assert_eq!(bytes.len() as u64, width * height * 4);
    let middle = ((height / 2 * width + width / 2) * 4) as usize;
    assert!(
        bytes[middle] > 250,
        "посередине белая фигура: {}",
        bytes[middle]
    );
    // Записи открывают ключом запуска. Без него нет ни съёмки, ни списка, а снимок без номера происшествия не угадать.
    let stranger = service.connect(&stranger).unwrap();
    let refused = stranger.act("diagnostics.capture", json!({}));
    assert!(matches!(refused, Err(Error::Refused(_))));
    assert!(read(&stranger, "diagnostics.captures", incident).is_err());
    assert!(service.stop().status.success());
}

/// Правка дошла до кадра другой программы, и журнал знает, как: из одной версии выросли два кадра, а соседней ветке до них дела нет.
#[test]
fn a_chain_leads_from_an_edit_to_every_frame_it_changed() {
    let machine = Machine::new("serve-chain");
    machine.write_settings(QUICK);
    let film = machine.film_with_a_tone();
    let doctor = machine.connector(&["--level", "edit", "--diagnostics"]);
    let service = machine.serve_on_a_card(Some(&film));
    let client = service.connect(&doctor).unwrap();
    // Длительности и просьбы пишут, только если человек их включил.
    let revision = mark(&client, "1s").unwrap().revision.0;
    frame(&client);
    frame(&client);
    let input = json!({ "about": format!("revision:{revision}"), "seconds": 60 });
    let chain = read(&client, "diagnostics.chain", input).unwrap();
    assert_eq!(chain["arrivals"].as_array().unwrap().len(), 2, "{chain}");
    let links = chain["links"].as_array().unwrap();
    let kin = |kind: &str| links.iter().filter(|own| own["kin"] == kind).count();
    assert_eq!(
        kin("origin"),
        1,
        "просьба, из-за которой вышла версия: {chain}"
    );
    let own = links.iter().find(|own| own["kin"] == "itself").unwrap();
    assert_eq!(own["said"], json!(["commands.applied"]));
    assert!(own["effects"].as_array().unwrap().len() >= 2, "{own}");
    let arrived = &chain["arrivals"][0];
    assert_eq!(arrived["by"], "clients.frame");
    assert!(arrived["after_ns"].as_i64().unwrap() > 0);

    let rows = |filter: Value| {
        let mut input = json!({ "seconds": 60, "names": ["clients.frame", "commands.applied"] });
        for (name, value) in filter.as_object().unwrap() {
            input[name] = value.clone();
        }
        let journal = read(&client, "diagnostics.journal", input).unwrap();
        journal["rows"].as_array().unwrap().clone()
    };
    let every = rows(json!({}));
    assert_eq!(rows(json!({ "branch": 1 })), every);
    assert_eq!(rows(json!({ "branch": 2 })), Vec::<Value>::new());
    // Время: только правка, без кадров после неё.
    let applied = every
        .iter()
        .find(|own| own["entry"]["name"] == "commands.applied");
    let at = applied.unwrap()["entry"]["written_ns"].clone();
    let moment = rows(json!({ "from_ns": at, "to_ns": at }));
    assert_eq!(moment.len(), 1, "{moment:?}");
    let two = json!({ "about": "revision:1", "operation": "own", "seconds": 1 });
    assert!(read(&client, "diagnostics.chain", two).is_err());
    assert!(service.stop().status.success());
}

/// Программа заказала перепривязку файла и спрашивает журнал по номеру работы: видна и её просьба, и версия, которой стала находка, и кадр,
/// где она уже есть.
#[test]
fn a_chain_leads_from_a_job_to_the_frame_with_its_edit() {
    let machine = Machine::new("serve-job-chain");
    machine.write_settings(QUICK);
    let film = machine.film_with_a_tone();
    let folder = machine.0.file("found");
    fs::create_dir(&folder).unwrap();
    let allowed = [
        "--level",
        "edit",
        "--diagnostics",
        "--folder",
        folder.to_str().unwrap(),
    ];
    let doctor = machine.connector(&allowed);
    let document = load_document(&film).unwrap().document;
    let source = &document.media_sources()[0];
    let found = folder.join("found.wav");
    fs::copy(source.asset_path().unwrap(), &found).unwrap();
    let service = machine.serve_on_a_card(Some(&film));
    let client = service.connect(&doctor).unwrap();
    frame(&client);
    let media = format!("media:{}", source.id().value());
    let input = json!({ "media": media, "path": found });
    let job = client.order("media.source.relink", input).unwrap().job;
    let done = client.wait_for_job(job, |_| ()).unwrap();
    let JobState::Done { result: Some(told) } = done.state else {
        panic!("файл не встал на место: {done:?}");
    };
    frame(&client);

    let input = json!({ "about": format!("job:{}", job.0), "seconds": 60 });
    let chain = read(&client, "diagnostics.chain", input).unwrap();
    let links = chain["links"].as_array().unwrap();
    let revision = format!("revision:{}", told["revision"]);
    let version = links.iter().find(|own| own["id"] == *revision);
    let version = version.unwrap_or_else(|| panic!("нет {revision}: {chain}"));
    assert_eq!(version["kin"], "consequence");
    assert_eq!(version["said"], json!(["commands.applied"]));
    let is_job = |cause: &Value| *cause == format!("job:{}", job.0);
    let causes = version["causes"].as_array().unwrap();
    assert!(causes.iter().any(is_job), "{version}");
    // Первый кадр рисовали до находки, и к ней он не относится.
    let arrivals = chain["arrivals"].as_array().unwrap();
    let frames = arrivals.iter().filter(|own| own["by"] == "clients.frame");
    assert_eq!(frames.count(), 1, "{chain}");
    assert!(service.stop().status.success());
}

#[test]
fn a_report_of_a_service_is_checked_without_the_service() {
    let machine = Machine::new("serve-report");
    machine.write_settings(QUICK);
    let film = machine.film_with_a_tone();
    let folder = machine.0.file("reports");
    fs::create_dir(&folder).unwrap();
    let allowed = [
        "--level",
        "edit",
        "--diagnostics",
        "--engineering",
        "--folder",
        folder.to_str().unwrap(),
    ];
    let doctor = machine.connector(&allowed);
    let service = machine.serve_on_a_card(Some(&film));
    let client = service.connect(&doctor).unwrap();
    frame(&client);
    let taken = client.act("diagnostics.capture", json!({})).unwrap();
    let path = folder.join("report");
    let input = json!({ "incident": taken["incident"], "path": path });
    client.act("diagnostics.save_report", input).unwrap();
    assert!(service.stop().status.success());

    let (code, told) = checked(&machine, &path);
    assert_eq!(code, Some(0), "{told}");
    for words in [
        "The report is whole and every file in it can be read.",
        "Structure of the project, without names, texts, drawings and paths",
        "Left out by the person who saved it:",
        "What this report cannot tell:",
    ] {
        assert!(told.contains(words), "нет «{words}» в:\n{told}");
    }
    let manifest = fs::read_to_string(path.join("manifest.json")).unwrap();
    assert!(
        manifest.contains("libavcodec") && manifest.contains("Vulkan 1."),
        "{manifest}"
    );
    // Имён, путей и папок человека нет ни в одном файле.
    let home = machine.0.file("");
    for file in fs::read_dir(&path).unwrap().flatten() {
        let content = fs::read(file.path()).unwrap();
        let content = String::from_utf8_lossy(&content);
        assert!(
            !content.contains(home.to_str().unwrap()),
            "{:?}",
            file.path()
        );
    }

    // Порча и чужая папка различимы по коду возврата.
    let journal = fs::read_dir(&path).unwrap().flatten();
    let mut journal = journal.filter(|file| {
        file.path()
            .extension()
            .is_some_and(|own| own == "fcjournal")
    });
    let journal = journal.next().unwrap().path();
    let mut content = fs::read(&journal).unwrap();
    let middle = content.len() / 2;
    content[middle] ^= 0xff;
    fs::write(&journal, content).unwrap();
    let (code, told) = checked(&machine, &path);
    assert_eq!(code, Some(1), "{told}");
    assert!(told.contains("The report is damaged."), "{told}");
    let (code, told) = checked(&machine, &folder);
    assert_eq!(code, Some(2), "{told}");
}

/// Чужая «папка отчёта» из каналов и ссылок. Настоящая программа не встаёт на канале, по ссылке не идёт и отвечает кодом.
#[test]
fn a_folder_made_to_hang_the_check_does_not_hang_it() {
    use std::os::unix::fs::symlink;
    let machine = Machine::new("check-report-traps");
    let folder = machine.film_with_a_tone().with_file_name("report");
    let pipe = |name: &str| {
        use rustix::fs::{CWD, FileType, Mode, mknodat};
        let mode = Mode::RUSR | Mode::WUSR;
        mknodat(CWD, folder.join(name), FileType::Fifo, mode, 0).unwrap();
    };
    fs::create_dir(&folder).unwrap();
    pipe("seal.json");
    let asked = Instant::now();
    let (code, words) = checked(&machine, &folder);
    assert_eq!(code, Some(2), "{words}");
    assert!(words.contains("not a regular file"), "{words}");
    // Печать — ссылка на настоящую печать рядом: по ней не ходят.
    fs::remove_file(folder.join("seal.json")).unwrap();
    let outside = folder.with_file_name("outside.json");
    fs::write(&outside, r#"{"manifest_bytes":2,"manifest_crc32":0}"#).unwrap();
    symlink(&outside, folder.join("seal.json")).unwrap();
    pipe("manifest.json");
    let (code, words) = checked(&machine, &folder);
    assert_eq!(code, Some(2), "{words}");
    // Время вышло бы только через минуту: ответ пришёл не из-за него.
    assert!(asked.elapsed() < Duration::from_secs(30));
}
