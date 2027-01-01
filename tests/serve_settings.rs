//! Настройки у службы без окна, настоящими отдельными процессами: их меняет чужая программа, соседняя служба и человек в
//! редакторе текста, а файл у всех один.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client, Entrance, Error, Launch, News,
    protocol::{EventBody, Place, Right, Topic, VariantId},
};
use serde_json::{Value, json};
use service::*;
use std::{
    io::{BufRead as _, BufReader, Write as _},
    os::unix::net::UnixStream,
    path::PathBuf,
};

const CHANGES: &[&str] = &["--level", "edit", "--change-settings"];

fn file_of(machine: &Machine) -> PathBuf {
    machine.0.file("config/fasticreator/workspace.toml")
}

fn text_of(machine: &Machine) -> String {
    std::fs::read_to_string(file_of(machine)).unwrap()
}

fn read(client: &Client, query: &str, input: Value) -> Result<Value, Error> {
    let main = Place::root(VariantId(1));
    let page = client.pages(query, input, main).next();
    page.unwrap().map(|page| page.items)
}

fn value(client: &Client, name: &str) -> Value {
    let told = read(client, "settings.get", json!({ "names": [name] })).unwrap();
    told["values"][name].clone()
}

fn set(client: &Client, name: &str, value: impl Into<Value>) -> Result<Value, Error> {
    let value: Value = value.into();
    client.act("settings.set", json!({ "values": { name: value } }))
}

/// Две службы и человек с редактором текста правят один файл разом. Каждый меняет своё, и целы все: и числа, и комментарии, и
/// ключи, которых программа не знает.
#[test]
fn two_services_and_a_person_share_one_file() {
    let machine = Machine::new("settings-shared");
    machine.write_settings(
        "# Моя машина\nscale = \"125\" # для монитора\n\n[noise]\n# зал с кондиционером\nstrength = 40\n\n[friend]\nkey = 1\n",
    );
    // Среди меняемого есть настройка хода вычислений: на неё нужно ещё инженерное право.
    let tunes = [CHANGES, &["--engineering"]].concat();
    let helper = machine.connector(&tunes);
    let films = [machine.film(), machine.film_with_a_tone()];
    let services = films.map(|film| machine.serve(Some(&film)));
    let [ann, bob] = services
        .each_ref()
        .map(|service| service.connect(&helper).unwrap());
    bob.subscribe(&[Topic::Settings]).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| (1..=60).for_each(|own| drop(set(&ann, "noise.strength", own).unwrap())));
        scope.spawn(|| {
            (11..=70).for_each(|own| drop(set(&bob, "proxies.heavy_percent", own).unwrap()))
        });
    });
    for (client, name, expected) in [
        (&ann, "proxies.heavy_percent", 70),
        (&bob, "noise.strength", 60),
    ] {
        wait("чужая перемена", || {
            value(client, name) == expected
        });
    }
    // О перемене соседней службы программа узнаёт так же, как о своей.
    let mut heard = Vec::new();
    while !heard.contains(&"noise.strength".to_owned()) {
        match bob.next_news(PATIENCE).unwrap() {
            Some(News::Event(event)) => match event.body {
                EventBody::SettingsChanged { names, .. } => heard.extend(names),
                other => panic!("ждали новости о настройках: {other:?}"),
            },
            other => panic!("ждали события: {other:?}"),
        }
    }
    // Человек дописал своё, пока обе службы работают.
    let by_hand = text_of(&machine).replace("strength = 60", "strength = 60\nframes = 2 # проба");
    std::fs::write(file_of(&machine), by_hand).unwrap();
    for client in [&ann, &bob] {
        wait("правка руками", || {
            value(client, "noise.frames") == 2
        });
    }
    set(&ann, "interface.theme", "light").unwrap();
    wait("запись", || {
        text_of(&machine).contains("theme = \"light\"")
    });
    let text = text_of(&machine);
    let kept = [
        "# Моя машина",
        "scale = \"125\" # для монитора",
        "# зал с кондиционером\nstrength = 60\nframes = 2 # проба",
        "[friend]\nkey = 1",
        "heavy_percent = 70",
    ];
    for kept in kept {
        assert!(text.contains(kept), "пропало «{kept}»:\n{text}");
    }
    for service in services {
        assert!(service.stop().status.success());
    }
}

/// Закрытое меняет сам владелец, в своём файле, и служба слушается сразу: перезапускать её не надо.
#[test]
fn the_service_obeys_the_owner_while_it_runs() {
    let machine = Machine::new("settings-live");
    machine.write_settings("autosave = false\n");
    let film = machine.film();
    let before = markers_in(&film);
    let helper = machine.connector(&["--level", "edit", "--diagnostics"]);
    let service = machine.serve(Some(&film));
    let client = service.connect(&helper).unwrap();
    let journal = || read(&client, "diagnostics.journal", json!({}));
    journal().unwrap();
    // Чёрный ящик выключают — он молчит, а пять секунд — самый короткий срок автосохранения.
    machine.write_settings(
        "autosave = true\nautosave_seconds = 5\n[black_box.memory]\nenabled = false\n",
    );
    wait("чёрный ящик выключен", || {
        journal().is_err_and(|error| error.reason() == Some("recording.off"))
    });
    mark(&client, "1s").unwrap();
    wait("автосохранение", || {
        markers_in(&film) == before + 1
    });
    assert!(service.stop().status.success());
}

/// Перемена, которую система застала раньше срока записи, всё равно в файле, а служба перед уходом ни на что не жалуется.
#[test]
fn a_change_made_just_before_the_end_is_kept() {
    let machine = Machine::new("settings-end");
    let helper = machine.connector(CHANGES);
    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    let told = set(&client, "noise.strength", 33).unwrap();
    assert_eq!(told["changed"], json!(["noise.strength"]));
    let output = service.stop();
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stderr).unwrap(), "");
    assert!(text_of(&machine).contains("strength = 33"));
    // Следующий запуск читает то же.
    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    assert_eq!(value(&client, "noise.strength"), 33);
}

/// Прав столько, сколько назвали ключом: ни ступень, ни диагностика настроек не открывают. Чего не показали, того нет ни в
/// журнале, ни в отказах.
#[test]
fn rights_come_from_the_command_line_and_values_stay_out_of_the_record() {
    const SECRET: &str = "secret-favourite-effect";
    let machine = Machine::new("settings-rights");
    machine.write_settings(&format!("favorite_effects = [\"{SECRET}\"]\n"));
    let film = machine.film();
    let launch = |options: &'static [&'static str]| {
        let (home, film) = (machine.0.path().to_owned(), film.clone());
        let launch = Launch::new(move || {
            let mut command = command_at(&home);
            command
                .arg("--serve")
                .arg(&film)
                .arg("--stdin")
                .args(options);
            command
        });
        Client::connect(launch, Entrance::Vouched, settings()).unwrap()
    };
    let doctor = launch(&["--level", "edit", "--diagnostics"]);
    let refused = read(&doctor, "settings.get", json!({})).unwrap_err();
    let missing = refused.refusal().unwrap().missing_right;
    assert_eq!(missing, Some(Right::ReadSettings));
    assert!(!format!("{refused:?}").contains(SECRET));
    let refused = set(&doctor, "library.favorite_effects", json!([SECRET])).unwrap_err();
    let missing = refused.refusal().unwrap().missing_right;
    assert_eq!(missing, Some(Right::ChangeSettings));
    let journal = read(&doctor, "diagnostics.journal", json!({ "seconds": 60 })).unwrap();
    assert!(!journal.to_string().contains(SECRET));
    doctor.close();

    let reader = launch(&["--read-settings"]);
    assert_eq!(value(&reader, "library.favorite_effects"), json!([SECRET]));
    let refused = set(&reader, "noise.strength", 5).unwrap_err();
    let missing = refused.refusal().unwrap().missing_right;
    assert_eq!(missing, Some(Right::ChangeSettings));
    reader.close();

    let trusted = launch(&["--change-settings", "--diagnostics"]);
    set(
        &trusted,
        "library.favorite_effects",
        json!([SECRET, "glow"]),
    )
    .unwrap();
    let journal = read(&trusted, "diagnostics.journal", json!({ "seconds": 60 })).unwrap();
    assert!(!journal.to_string().contains(SECRET), "{journal}");
    trusted.close();
}

/// Служба не затирает файла, которого не поняла, и говорит об этом тому, кто читает терминал.
#[test]
fn a_damaged_file_survives_the_service() {
    const DAMAGED: &str = "[noise\nstrength = 40\n";
    let machine = Machine::new("settings-damaged");
    machine.write_settings(DAMAGED);
    let text = text_of(&machine);
    let helper = machine.connector(CHANGES);
    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    let told = set(&client, "noise.strength", 5).unwrap();
    assert_eq!(told["trouble"], "settings.file_damaged");
    assert_eq!(value(&client, "noise.strength"), 5);
    let output = service.stop();
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(
        said.contains("settings file has a mistake on line 2")
            && said.contains("the last changes are lost"),
        "{said}"
    );
    assert_eq!(text_of(&machine), text);
}

/// Службе велели закончить посреди потока просьб о проекте и о настройках. На что ответила «готово», то записала и об этом рассказала;
/// остальным честно отказано. Последнего события настройкам не нужно: они не часть проекта.
#[test]
fn what_the_service_confirmed_at_its_end_is_in_the_file() {
    const ASKED: u64 = 4000;
    let machine = Machine::new("settings-last-words");
    let helper = machine.connector(CHANGES);
    let film = machine.film();
    let service = machine.serve(Some(&film));
    let listener = service.connect(&helper).unwrap();
    listener.subscribe(&[Topic::Settings]).unwrap();
    let expected = listener.situation().unwrap().revision;
    let socket = UnixStream::connect(&service.address).unwrap();
    socket.set_read_timeout(Some(PATIENCE)).unwrap();
    let (connector, secret) = &helper;
    let mut lines = vec![
        json!({ "type": "knock", "connector": connector, "secret": secret }),
        json!({ "type": "hello", "version": { "major": 0, "minor": 7 }, "name": "In a hurry" }),
    ];
    // Просьбы идут, не дожидаясь ответов: конец застанет службу посреди них.
    lines.extend((1..=ASKED).map(|number| match is_about_project(number) {
        true => json!({
            "type": "request", "id": number, "do": "edit", "operation": format!("hurry-{number}"),
            "place": { "variant": 1 }, "expected": expected,
            "commands": [{ "op": "marker.add", "input": { "at": format!("{number}s") } }],
        }),
        false => json!({
            "type": "request", "id": number, "do": "act", "operation": format!("hurry-{number}"),
            "action": "settings.set", "input": { "values": { "noise.strength": strength_at(number) } },
        }),
    }));
    let mut asks = socket.try_clone().unwrap();
    let (edits, confirmed, refused) = std::thread::scope(|scope| {
        scope.spawn(move || {
            for line in lines {
                // Служба ушла раньше, чем её обо всём попросили.
                if writeln!(asks, "{line}").is_err() {
                    return;
                }
            }
        });
        let (mut edits, mut confirmed, mut refused) = (0, (0, 0), Vec::new());
        let mut service = Some(service);
        for line in BufReader::new(&socket).lines() {
            let Ok(line) = line else { break };
            let answer: Value = serde_json::from_str(&line).unwrap();
            let Some(number) = answer["id"].as_u64() else {
                continue;
            };
            let kind = is_about_project(number);
            match answer["type"].as_str() {
                Some("refused") => refused.push((kind, answer["refusal"]["reason"].clone())),
                _ if refused.iter().any(|(former, _)| *former == kind) => {
                    panic!("после отказа приняли: {answer}")
                }
                Some("receipt") => edits += 1,
                _ => confirmed = (number, answer["output"]["version"].as_u64().unwrap()),
            }
            if number == 40 {
                let service = service.take().unwrap();
                scope.spawn(move || assert!(service.stop().status.success()));
            }
        }
        (edits, confirmed, refused)
    });
    let (number, version) = confirmed;
    // Сороковая просьба была о проекте.
    assert!(
        (39..ASKED).contains(&number),
        "служба ушла не посреди просьб"
    );
    assert!(
        [true, false]
            .iter()
            .all(|kind| refused.iter().any(|(own, _)| own == kind)),
        "отказали и правкам, и настройкам"
    );
    assert!(
        refused.iter().all(|(_, why)| *why == "session.closing"),
        "{refused:?}"
    );
    assert_eq!(markers_in(&film), edits);
    let written = format!("strength = {}", strength_at(number));
    assert!(
        text_of(&machine).contains(&written),
        "{written}: {}",
        text_of(&machine)
    );
    let mut told = 0;
    while let Ok(Some(News::Event(event))) = listener.next_news(PATIENCE) {
        if let EventBody::SettingsChanged { version, .. } = event.body {
            told = version;
        }
    }
    assert_eq!(told, version, "о последней перемене рассказали");
}

/// Просьбы идут вперемешку: через одну правка проекта.
fn is_about_project(number: u64) -> bool {
    number.is_multiple_of(2)
}

/// Каждая просьба меняет значение, и ни одна не возвращает к исходному.
fn strength_at(number: u64) -> u64 {
    number % 90 + 1
}
