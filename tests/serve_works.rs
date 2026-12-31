//! Службы редактора в настоящем отдельном процессе: чужая программа заказывает, видит итог и причину отказа, а конец службы работу не ждёт.
//!
//! Сети здесь нет: вместо неё — свой адрес на этом же компьютере.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client,
    protocol::{Job, JobState, Place, Value, VariantId},
};
use document::project_file::load_document;
use media_engine::test_support::media;
use serde_json::json;
use service::*;
use std::{net::TcpListener, path::Path, time::Instant};

fn does(client: &Client, action: &str, input: Value) -> Job {
    let job = client.order(action, input).unwrap().job;
    client.wait_for_job(job, |_| ()).unwrap()
}

fn result(job: &Job) -> &Value {
    match &job.state {
        JobState::Done { result } => result.as_ref().unwrap(),
        other => panic!("работа не вышла: {other:?}"),
    }
}

fn why(job: &Job) -> &str {
    match &job.state {
        JobState::Failed { refusal } => refusal.reason.as_deref().unwrap(),
        other => panic!("ждали неудачи: {other:?}"),
    }
}

/// Видеокарты нет, окна нет, а звук сбалансирован, потерянный файл найден, и всё это лежит в файле проекта.
#[test]
fn a_program_mixes_and_repairs_a_project_without_a_window() {
    let machine = Machine::new("serve-works");
    let film = machine.film_with_a_tone();
    let folder = machine.0.file("found");
    std::fs::create_dir(&folder).unwrap();
    let helper = machine.connector(&["--level", "edit", "--folder", folder.to_str().unwrap()]);
    let service = machine.serve(Some(&film));
    let client = service.connect(&helper).unwrap();

    let balanced = does(&client, "sound.balance", json!({ "loudness": -20.0 }));
    let loudness = result(&balanced)["loudness"].as_f64().unwrap();
    assert!((loudness + 20.0).abs() < 0.3, "{loudness}");

    let tone = media(
        "serve-tone.wav",
        "-f lavfi -i sine=frequency=440:duration=2:sample_rate=48000 -c:a pcm_s16le",
    );
    let found = folder.join("found.wav");
    std::fs::copy(tone, &found).unwrap();
    let document = load_document(&film).unwrap().document;
    let lost = format!("media:{}", document.media_sources()[0].id().value());
    let relink = |path: &Path| {
        let input = json!({ "media": lost, "path": path });
        does(&client, "media.source.relink", input)
    };
    assert_eq!(why(&relink(&folder.join("none.wav"))), "media.file_missing");
    let garbage = folder.join("garbage.wav");
    std::fs::write(&garbage, "это не звук").unwrap();
    assert_eq!(why(&relink(&garbage)), "media.file_unreadable");
    assert_eq!(result(&relink(&found))["media"], *lost);

    assert!(service.stop().status.success());
    let document = load_document(&film).unwrap().document;
    assert_ne!(document.settings().audio().master().db(), 0.0);
    let path = document.media_sources()[0].asset_path().unwrap();
    assert_eq!(Path::new(path), std::fs::canonicalize(&found).unwrap());
}

/// Право выходить в сеть даёт только ключ. Моделям негде лечь — работа говорит об этом, а путь видит один владелец.
#[test]
fn a_model_that_cannot_be_stored_is_an_honest_refusal() {
    let machine = Machine::new("serve-models");
    let film = machine.film();
    let modest = machine.connector(&["--level", "edit"]);
    let trusted = machine.connector(&["--level", "edit", "--network"]);
    let network = TcpListener::bind("127.0.0.1:0").unwrap();
    let own = machine.0.file("data/fasticreator");
    std::fs::create_dir_all(&own).unwrap();
    // На месте папки моделей — файл.
    std::fs::write(own.join("models"), "").unwrap();
    let service = machine.serve_behind(network.local_addr().unwrap(), &film);

    let wanted = json!({ "models": ["edgetam"] });
    let modest = service.connect(&modest).unwrap();
    let refused = modest.order("models.fetch", wanted.clone()).unwrap_err();
    assert_eq!(refused.reason(), Some("right.not_granted"));
    let page = modest.pages("models.list", json!({}), Place::root(VariantId(1)));
    let models = page.map(Result::unwrap).next().unwrap().items;
    let models = models.as_array().unwrap();
    assert!(models.iter().all(|model| model["state"] == "absent"));
    assert!(models.iter().all(|model| model["license"] != ""));

    let trusted = service.connect(&trusted).unwrap();
    let job = does(&trusted, "models.fetch", wanted);
    assert_eq!(why(&job), "model.not_stored");
    let home = machine.0.path().to_str().unwrap();
    assert!(!format!("{job:?}").contains(home), "{job:?}");
    assert!(service.stop().status.success());
}

/// Сеть молчит, а службу просят закончить: проект записан, и ждать скачивания она не стала.
#[test]
fn a_silent_network_does_not_hold_the_service() {
    let machine = Machine::new("serve-silence");
    let film = machine.film();
    let helper = machine.connector(&["--level", "edit", "--network"]);
    let network = TcpListener::bind("127.0.0.1:0").unwrap();
    let service = machine.serve_behind(network.local_addr().unwrap(), &film);
    let client = service.connect(&helper).unwrap();
    let ordered = client.order("models.fetch", json!({ "models": ["edgetam"] }));
    let job = ordered.unwrap().job;
    // К «сети» пришли и ждут ответа, которого не будет.
    let _asking = network.accept().unwrap();
    mark(&client, "1s").unwrap();
    let state = client.situation().unwrap().jobs.into_iter();
    let state = state.map(|own| (own.id, own.state));
    assert!(
        state
            .clone()
            .any(|(id, state)| id == job && !state.is_over())
    );
    let began = Instant::now();
    assert!(service.stop().status.success());
    assert!(began.elapsed() < PATIENCE / 4, "{:?}", began.elapsed());
    assert_eq!(markers_in(&film), 1);
}
