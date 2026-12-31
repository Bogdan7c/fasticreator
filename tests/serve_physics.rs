//! Почему физику посчитали заново: по журналу настоящей службы, чужой программой за локальным каналом.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client,
    protocol::{Place, VariantId},
};
use serde_json::{Value, json};
use service::*;
use std::time::{Duration, Instant};

fn main_montage() -> Place {
    Place::root(VariantId(1))
}

/// Правит ручки фигуры и говорит, какой стала версия.
fn reshape(client: &Client, clip: &str, values: Value) -> u64 {
    let revision = client.situation().unwrap().revision;
    let edit = client.edit(main_montage(), revision);
    let edit = edit.command("shape.set", json!({ "clip": clip, "values": values }));
    edit.send().unwrap().revision.0
}

/// Кадр ближе к концу падения: до него физику обязаны досчитать.
fn look(client: &Client) {
    let size = json!({ "width": 160, "height": 90 });
    let input = json!({ "at": "1.8s", "within": size });
    let frame = client.picture(input, main_montage()).unwrap();
    assert!(!frame.lease.is_draft, "{:?}", frame.lease);
}

/// Сколько раз мир считали и с чем.
fn counted(client: &Client) -> Vec<Value> {
    entries_of(client, "physics.compared")
}

/// Записи журнала по порядку, числа — по именам.
fn entries_of(client: &Client, name: &str) -> Vec<Value> {
    let asked = json!({ "subsystems": ["physics"], "seconds": 600 });
    let page = client.pages("diagnostics.journal", asked, main_montage());
    let items = page.last().unwrap().unwrap().items;
    let rows = items["rows"].as_array().unwrap().iter();
    let entries = rows.map(|row| &row["entry"]);
    let entries = entries.filter(|entry| entry["name"] == name);
    let told = entries.map(|entry| {
        let values = entry["values"].as_array().unwrap().iter();
        let mut told: serde_json::Map<String, Value> = values
            .map(|own| {
                (
                    own["name"].as_str().unwrap().to_owned(),
                    own["whole"].clone(),
                )
            })
            .collect();
        told.insert("causes".to_owned(), entry["causes"].clone());
        Value::Object(told)
    });
    told.collect()
}

/// Служба досчитать падение не смогла: кадр отдан черновым и назвал причину, а в журнале и среди происшествий это лежит без всяких просьб.
#[test]
fn a_fall_that_was_never_counted_is_told_three_ways() {
    let machine = Machine::new("serve-broken-physics");
    let film = machine.film_with_a_fall();
    let helper = machine.connector(&["--level", "edit", "--diagnostics"]);
    let service = machine.serve_on_a_card(Some(&film));
    let client = service.connect(&helper).unwrap();
    let revision = client.situation().unwrap().revision;
    let edit = client.edit(main_montage(), revision);
    let shape = json!({ "shape": { "kind": "rectangle" } });
    let box_that_breaks = json!({ "new": {
        "name": engine::solids::on_purpose::named(20), "content": shape,
        "timeline": { "start": "0s", "end": "2s" },
    } });
    let edit = edit.command_as("box", "clip.connect", box_that_breaks);
    let edit = edit.command(
        "physics.add",
        json!({ "clip": { "$created": "box" }, "physics": { "values": { "acts": "solid" } } }),
    );
    edit.send().unwrap();

    let size = json!({ "width": 160, "height": 90 });
    let input = json!({ "at": "1.8s", "within": size });
    let frame = client.picture(input, main_montage()).unwrap();
    assert!(frame.lease.is_draft);
    assert_eq!(frame.lease.lacking, ["physics"]);

    let failed = entries_of(&client, "physics.failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    // Отказала здесь не видеокарта, а подстроенный сбой: записи шагов не подошли.
    assert_eq!(failed[0]["because"], 1);
    assert!(failed[0]["done_steps"].as_u64() >= Some(20));
    // Пока время после беды ещё пишут, известно лишь, что она случилась. Чем она была, скажет готовый рассказ.
    let started = Instant::now();
    loop {
        let incidents = client.pages("diagnostics.incidents", json!({}), main_montage());
        let incidents = incidents.last().unwrap().unwrap().items;
        if incidents.to_string().contains("\"physics_failed\"") {
            break;
        }
        assert!(started.elapsed() < PATIENCE, "{incidents:#}");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(service.stop().status.success());
}

/// Цвет препятствия физике не виден, и всё взято готовым. Силуэт виден, и посчитано с первого шага, а клип назван.
#[test]
fn the_journal_tells_a_new_colour_from_a_new_silhouette() {
    let machine = Machine::new("serve-physics");
    let film = machine.film_with_a_fall();
    let helper = machine.connector(&["--level", "edit", "--diagnostics"]);
    let service = machine.serve_on_a_card(Some(&film));
    let client = service.connect(&helper).unwrap();
    let clips = client.pages("clip.list", json!({}), main_montage()).next();
    let clips = clips.unwrap().unwrap().items;
    let lower = clips
        .as_array()
        .unwrap()
        .iter()
        .max_by_key(|clip| clip["track"].to_string());
    let floor = lower.unwrap()["clip"].as_str().unwrap();

    look(&client);
    let paint = json!({ "fill_color": { "color": [1.0, 0.0, 0.0, 1.0] } });
    let painted = reshape(&client, floor, paint);
    look(&client);
    let narrowed = reshape(&client, floor, json!({ "width": 300.0 }));
    look(&client);

    let told = counted(&client);
    let [first, after_paint, after_narrow] = &told[..] else {
        panic!("ждали трёх расчётов: {told:?}");
    };
    let steps = &first["steps"];
    assert_eq!(
        (&first["because"], &first["kept_steps"]),
        (&json!(0), &json!(0))
    );
    let number: u64 = floor.strip_prefix("clip:").unwrap().parse().unwrap();
    assert_eq!(
        *after_paint,
        json!({
            "because": 2, "kept_steps": steps, "steps": steps, "clip": 0,
            "causes": [format!("revision:{painted}")],
        })
    );
    assert_eq!(
        *after_narrow,
        json!({
            "because": 4, "kept_steps": 0, "steps": steps, "clip": number,
            "causes": [format!("revision:{narrowed}")],
        })
    );
    assert!(service.stop().status.success());
}
