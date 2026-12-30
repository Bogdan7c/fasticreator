//! Личные полки у службы без окна, настоящими отдельными процессами: на них кладут чужая программа, соседняя служба и человек, а файлы и
//! папки у всех одни.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client, Entrance, Error, Launch, News,
    protocol::{EventBody, Place, Right, ShelfName, Topic, VariantId},
};
use serde_json::{Value, json};
use service::*;
use std::{
    io::{BufRead as _, BufReader, Write as _},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
};

const KEEPER: &[&str] = &["--level", "edit", "--change-shelves"];
const CUBE: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";

fn main_montage() -> Place {
    Place::root(VariantId(1))
}

fn list_file(machine: &Machine, name: &str) -> PathBuf {
    let folder = machine.0.file("config/fasticreator");
    std::fs::create_dir_all(&folder).unwrap();
    folder.join(name)
}

fn read(client: &Client, query: &str, input: Value) -> Result<Value, Error> {
    let page = client.pages(query, input, main_montage()).next();
    page.unwrap().map(|page| page.items)
}

fn names(client: &Client, shelf: &str) -> Vec<String> {
    let listed = read(client, "shelf.list", json!({ "shelf": shelf })).unwrap();
    let items = listed["items"].as_array().unwrap().iter();
    let name = |item: &Value| item["name"].as_str().unwrap().to_owned();
    items.map(name).collect()
}

fn put_curve(client: &Client, name: &str) -> Result<Value, Error> {
    let input = json!({ "shelf": "curves", "name": name, "content": "hold" });
    client.act("shelf.put", input)
}

fn send(client: &Client, op: &str, input: Value) -> Vec<String> {
    let revision = client.situation().unwrap().revision;
    let edit = client.edit(main_montage(), revision).command(op, input);
    let created = serde_json::to_value(edit.send().unwrap().created).unwrap();
    let created = created.as_array().cloned().unwrap_or_default();
    let object = |one: &Value| one["object"].as_str().unwrap().to_owned();
    created.iter().map(object).collect()
}

/// Две службы и человек с редактором текста держат одну полку. Каждый кладёт своё, и целы все, вместе с тем, чего программа не знает.
#[test]
fn two_services_and_a_person_share_one_shelf() {
    let machine = Machine::new("shelves-shared");
    let file = list_file(&machine, "curves.json");
    let by_hand =
        r#"{ "curves": [ { "name": "By hand", "easing": "hold", "author": "me" } ], "future": 7 }"#;
    std::fs::write(&file, by_hand).unwrap();
    let helper = machine.connector(KEEPER);
    let films = [machine.film(), machine.film_with_a_tone()];
    let services = films.map(|film| machine.serve(Some(&film)));
    let [ann, bob] = services
        .each_ref()
        .map(|service| service.connect(&helper).unwrap());
    bob.subscribe(&[Topic::Shelves]).unwrap();
    std::thread::scope(|scope| {
        for (client, own) in [(&ann, "ann"), (&bob, "bob")] {
            scope.spawn(move || {
                for number in 10..50 {
                    put_curve(client, &format!("{own} {number}")).unwrap();
                }
            });
        }
    });
    for client in [&ann, &bob] {
        wait("чужие вещи", || {
            names(client, "curves").len() == 81
        });
    }
    // О вещи соседней службы программа узнаёт так же, как о своей.
    let mut heard = Vec::new();
    while !heard.contains(&"ann 49".to_owned()) {
        match bob.next_news(PATIENCE).unwrap() {
            Some(News::Event(event)) => match event.body {
                EventBody::ShelfChanged { shelf, items, .. } => {
                    assert_eq!(shelf, ShelfName::Curves);
                    let items = items.unwrap_or_default().into_iter();
                    heard.extend(items.map(|item| item.name));
                }
                other => panic!("ждали новости о полке: {other:?}"),
            },
            other => panic!("ждали события: {other:?}"),
        }
    }
    let written: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(written["future"], 7);
    assert_eq!(written["curves"][0]["author"], "me");
    assert_eq!(written["curves"].as_array().unwrap().len(), 81);
    for service in services {
        assert!(service.stop().status.success());
    }
}

/// Служба умеет с полками всё, что и окно, кроме «показать папку»: кладёт присланное и файлы, берёт из монтажа, отдаёт наружу. После
/// перезапуска всё на месте.
#[test]
fn a_service_keeps_every_shelf_without_a_window() {
    let machine = Machine::new("shelves-all");
    let film = machine.film();
    let folder = machine.0.path().display().to_string();
    let options = [KEEPER, &["--own-effects", "--folder", &folder]].concat();
    let helper = machine.connector(&options);
    let service = machine.serve(Some(&film));
    let client = service.connect(&helper).unwrap();

    let title = json!({ "new": {
        "content": { "text": { "text": "Anna" } }, "timeline": { "start": "1s", "end": "3s" },
    } });
    let created = send(&client, "clip.connect", title);
    let title = created.iter().find(|id| id.starts_with("clip:")).unwrap();
    let kind = json!({ "named": { "name": "gaussian_blur", "values": { "radius": 7.5 } } });
    let created = send(
        &client,
        "effect.add",
        json!({ "clip": title, "kind": kind }),
    );
    let blur = created.iter().find(|id| id.starts_with("effect:")).unwrap();
    let from = |shelf: &str, name: &str, from: &str| {
        let input = json!({ "shelf": shelf, "name": name, "from": from });
        client.act("shelf.put", input).unwrap()
    };
    let told = from("effect_presets", "Soft", blur);
    assert_eq!(told["effect"], "gaussian_blur");
    from("title_styles", "Mine", title);
    // Встроенный эффект на полку своим именем не встанет: имя занято самой программой.
    let taken = json!({ "shelf": "effects", "name": "gaussian_blur", "from": blur });
    let taken = client.act("shelf.put", taken).unwrap_err();
    assert_eq!(taken.reason(), Some("shelf.name_taken"));
    from("effects", "my_blur", blur);
    let folded = send(&client, "graphic.fold", json!({ "clips": [title] }));
    let graphic = folded.iter().find(|id| id.starts_with("clip:")).unwrap();
    from("templates", "Plate", graphic);

    let font =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/theme/fonts/JetBrainsMono-Regular.ttf");
    std::fs::copy(font, machine.0.file("mono.ttf")).unwrap();
    std::fs::write(machine.0.file("Warm.cube"), CUBE).unwrap();
    for (shelf, file) in [("fonts", "mono.ttf"), ("luts", "Warm.cube")] {
        let input = json!({ "shelf": shelf, "path": machine.0.file(file) });
        client.act("shelf.import", input).unwrap();
    }
    // Прочитанное с полки сразу годится правке: ничего переписывать программе не нужно.
    let content = |shelf: &str, name: &str| {
        let own = json!({ "shelf": shelf, "name": name });
        read(&client, "shelf.get", own).unwrap()["content"].clone()
    };
    for kind in [
        json!({ "own": { "code": content("effects", "my_blur") } }),
        json!({ "lut": { "table": content("luts", "Warm.cube") } }),
    ] {
        let input = json!({ "clip": graphic, "kind": kind });
        let created = send(&client, "effect.add", input);
        assert!(created.iter().any(|id| id.starts_with("effect:")));
    }
    let out = machine.0.file("out");
    std::fs::create_dir(&out).unwrap();
    for (shelf, name) in [
        ("effects", "my_blur"),
        ("luts", "Warm.cube"),
        ("templates", "Plate"),
    ] {
        let input = json!({ "shelf": shelf, "name": name, "path": out });
        let told = client.act("shelf.export", input).unwrap();
        let path = Path::new(told["path"].as_str().unwrap());
        assert!(path.starts_with(&out) && path.exists(), "{told}");
    }
    client.close();
    assert!(service.stop().status.success());

    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    let kept = [
        ("effect_presets", "Soft"),
        ("title_styles", "Mine"),
        ("effects", "my_blur"),
        ("templates", "Plate"),
        ("fonts", "mono.ttf"),
        ("luts", "Warm.cube"),
    ];
    for (shelf, name) in kept {
        assert_eq!(names(&client, shelf), [name], "{shelf}");
    }
    let soft = json!({ "shelf": "effect_presets", "effect": "gaussian_blur", "name": "Soft" });
    let told = read(&client, "shelf.get", soft).unwrap();
    assert_eq!(told["content"]["radius"], 7.5);
    // Отданный эффект возвращается своей папкой: он целый.
    let exported =
        json!({ "shelf": "effects", "path": out.join("my_blur"), "if_exists": "add_number" });
    let told = client.act("shelf.import", exported).unwrap();
    assert_eq!(
        (&told["name"], &told["changed"]),
        (&json!("my_blur"), &json!(false))
    );
}

/// Набор, который положила одна программа, другая надевает на клип, и картинка становится другой.
#[test]
fn a_preset_from_the_shelf_reaches_the_picture() {
    let machine = Machine::new("shelves-picture");
    let film = machine.film_with_a_tone();
    let helper = machine.connector(KEEPER);
    let service = machine.serve_on_a_card(Some(&film));
    let [giver, taker] = [(); 2].map(|()| service.connect(&helper).unwrap());
    let shapes = json!({ "kind": "shape" });
    let page = taker.pages("clip.list", shapes, main_montage()).next();
    let shape = page.unwrap().unwrap().items[0]["clip"].clone();
    let kind = json!({ "named": { "name": "correction" } });
    let created = send(&taker, "effect.add", json!({ "clip": shape, "kind": kind }));
    let effect = created.iter().find(|id| id.starts_with("effect:")).unwrap();
    let middle = || {
        let input = json!({ "at": "1s", "within": { "width": 320, "height": 180 } });
        let picture = taker.picture(input, main_montage()).unwrap();
        let at = (picture.height / 2 * picture.width + picture.width / 2) as usize * 4;
        <[u8; 3]>::try_from(&picture.pixels[at..at + 3]).unwrap()
    };
    let before = middle();
    let preset = json!({
        "shelf": "effect_presets", "effect": "correction", "name": "Dark", "content": { "exposure": -3.0 },
    });
    giver.act("shelf.put", preset).unwrap();
    let own = json!({ "shelf": "effect_presets", "effect": "correction", "name": "Dark" });
    let values = read(&taker, "shelf.get", own).unwrap()["content"].clone();
    let set = json!({ "clip": shape, "effect": effect, "values": values });
    send(&taker, "effect.set", set);
    let after = middle();
    assert!(before[0] > 250 && after[0] < 150, "{before:?} {after:?}");
}

/// Файла, которого служба не поняла, она не трогает и говорит об этом: просившему — отказом, владельцу — в терминале. Починили — снова
/// работает.
#[test]
fn a_damaged_shelf_survives_the_service() {
    const DAMAGED: &str = "{ \"curves\": [ { \"name\": \"Mine\", ";
    let machine = Machine::new("shelves-damaged");
    let file = list_file(&machine, "curves.json");
    std::fs::write(&file, DAMAGED).unwrap();
    let helper = machine.connector(KEEPER);
    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    let refused = put_curve(&client, "Other").unwrap_err();
    assert_eq!(refused.reason(), Some("shelf.file_damaged"));
    let private = machine.0.path().display().to_string();
    assert!(!format!("{refused:?}").contains(&private), "{refused:?}");
    let listed = read(&client, "shelf.list", json!({ "shelf": "curves" })).unwrap();
    assert_eq!(listed["trouble"], "shelf.file_damaged");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), DAMAGED);
    // Соседние полки от этого не страдают.
    let preset = json!({
        "shelf": "effect_presets", "effect": "gaussian_blur", "name": "Soft", "content": { "radius": 3.0 },
    });
    client.act("shelf.put", preset).unwrap();
    std::fs::write(
        &file,
        r#"{ "curves": [ { "name": "Mine", "easing": "hold" } ] }"#,
    )
    .unwrap();
    wait("починенный файл", || {
        put_curve(&client, "Other").is_ok()
    });
    assert_eq!(names(&client, "curves"), ["Mine", "Other"]);
    let output = service.stop();
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    let complaint = "curves.json could not be read, so it was left as it is.";
    assert_eq!(said.matches(complaint).count(), 1, "{said}");
}

/// Служба без постоянной двери, которую программа запустила себе сама: права у неё те, что в ключах.
#[test]
fn a_launched_service_has_the_rights_of_its_keys() {
    let machine = Machine::new("shelves-keys");
    let launch = |options: &'static [&'static str]| {
        let home = machine.0.path().to_owned();
        let launch = Launch::new(move || {
            let mut command = command_at(&home);
            let command_line = ["--serve", "--stdin", "--level", "edit"];
            command.args(command_line).args(options);
            command
        });
        Client::connect(launch, Entrance::Vouched, settings()).unwrap()
    };
    let plain = launch(&[]);
    let refused = put_curve(&plain, "Mine").unwrap_err();
    let missing = refused.refusal().unwrap().missing_right;
    assert_eq!(missing, Some(Right::ChangeShelves));
    assert_eq!(names(&plain, "curves"), Vec::<String>::new());
    plain.close();
    let keeper = launch(&["--change-shelves"]);
    put_curve(&keeper, "Mine").unwrap();
    assert_eq!(names(&keeper, "curves"), ["Mine"]);
    keeper.close();
}

/// Службе велели закончить посреди потока просьб. На что ответила «готово», то лежит на диске; остальным честно отказано, а файл цел.
#[test]
fn what_the_service_confirmed_at_its_end_is_on_the_shelf() {
    const ASKED: u64 = 3000;
    let machine = Machine::new("shelves-last-words");
    let helper = machine.connector(KEEPER);
    let service = machine.serve(None);
    let socket = UnixStream::connect(&service.address).unwrap();
    socket.set_read_timeout(Some(PATIENCE)).unwrap();
    let (connector, secret) = &helper;
    let mut lines = vec![
        json!({ "type": "knock", "connector": connector, "secret": secret }),
        json!({ "type": "hello", "version": { "major": 0, "minor": 6 }, "name": "In a hurry" }),
    ];
    // Просьбы идут, не дожидаясь ответов: конец застанет службу посреди них.
    lines.extend((1..=ASKED).map(|number| {
        json!({
            "type": "request", "id": number, "do": "act", "operation": format!("hurry-{number}"),
            "action": "shelf.put",
            "input": { "shelf": "curves", "name": format!("curve {number}"), "content": "hold" },
        })
    }));
    let mut asks = socket.try_clone().unwrap();
    let (confirmed, refused) = std::thread::scope(|scope| {
        scope.spawn(move || {
            for line in lines {
                // Служба ушла раньше, чем её обо всём попросили.
                if writeln!(asks, "{line}").is_err() {
                    return;
                }
            }
        });
        let (mut confirmed, mut refused) = (Vec::new(), Vec::new());
        let mut service = Some(service);
        for line in BufReader::new(&socket).lines() {
            let Ok(line) = line else { break };
            let answer: Value = serde_json::from_str(&line).unwrap();
            let Some(number) = answer["id"].as_u64() else {
                continue;
            };
            match answer["type"].as_str() {
                Some("refused") => refused.push(answer["refusal"]["reason"].clone()),
                _ => confirmed.push(format!("curve {number}")),
            }
            if number == 40 {
                let service = service.take().unwrap();
                scope.spawn(move || assert!(service.stop().status.success()));
            }
        }
        (confirmed, refused)
    });
    assert!(
        confirmed.len() >= 40 && !refused.is_empty(),
        "служба ушла не посреди просьб"
    );
    assert!(
        refused.iter().all(|why| *why == "session.closing"),
        "{refused:?}"
    );
    let file = std::fs::read(list_file(&machine, "curves.json")).unwrap();
    let file: Value = serde_json::from_slice(&file).unwrap();
    let kept = file["curves"].as_array().unwrap().iter();
    let kept: Vec<_> = kept.map(|own| own["name"].as_str().unwrap()).collect();
    assert_eq!(kept, confirmed, "на диске ровно то, на что ответили");
}
