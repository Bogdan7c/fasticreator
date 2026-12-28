//! Мастерская: человек режет дорожку, один помощник красит, другой собирает три варианта в трёх ветках, третий смотрит. Все
//! сразу, каждый в своём потоке. Потом варианты сравнивают, лучший принимают, а намеренный спор и обрыв связи посреди
//! подтверждения ничего не портят.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    branch::{everything_of, object, only, property},
    desk::{Client, Desk, MAIN, clips, command, fade, settings, turn},
    folder::Folder,
};
use document::{
    editor::{DocumentOrigin, SaveTarget},
    project_file::{AtomicProjectWriter, ProjectRecord, load_document, save_document},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};

const STEPS: u32 = 12;

fn split(clip: &str, at: f64) -> Command {
    command(
        "clip.split",
        json!({ "clips": [clip], "at": format!("{at}s") }),
    )
}

fn colour(clip: &str, radius: f64) -> Command {
    let kind = json!({ "named": { "name": "gaussian_blur", "values": { "radius": radius } } });
    command("effect.add", json!({ "clip": clip, "kind": kind }))
}

/// Ставит правку, пока та не пройдёт: чужая работа рядом отодвигает документ, но не мешает.
fn until_done(client: &Client, variant: VariantId, key: &str, commands: &[Command]) -> Receipt {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let key = format!("{key}/{attempt}");
        match client.send_in(variant, &key, commands.to_vec()) {
            Ok(receipt) => return receipt,
            Err(refusal) if refusal.code == RefusalCode::Busy && attempt < 100 => {}
            Err(refusal) => panic!("{key}: {refusal:?}"),
        }
    }
}

/// Прочитанное сходится само с собой: ветки не показывают чужого, а каждая версия читается целиком.
fn watch(client: &Client, is_over: &AtomicBool) -> u32 {
    let mut looks = 0;
    let mut last = std::collections::BTreeMap::new();
    while !is_over.load(Ordering::Relaxed) || looks == 0 {
        for variant in client.list() {
            let page = client
                .read_in(variant.id, "project.get", json!({}))
                .unwrap();
            let former = last.insert(variant.id, page.revision);
            assert!(former <= Some(page.revision), "версии идут вперёд");
            if variant.parent.is_some() {
                // Сравнение не ждёт правок и не мешает им, что бы вокруг ни делали.
                client
                    .read_in(variant.id, "variant.compare", json!({}))
                    .unwrap();
            }
        }
        looks += 1;
    }
    looks
}

#[test]
fn four_hands_and_three_versions_of_a_film() {
    let desk = Desk::new();
    let window = desk.owner();
    let edits = [
        Right::ReadProject,
        Right::ReadContent,
        Right::EditDirectly,
        Right::EditOwnVariant,
    ];
    let painter = desk.join("painter", edits.map(allow).to_vec());
    let builder = desk.join(
        "builder",
        vec![
            allow(Right::ReadProject),
            allow(Right::ReadContent),
            allow(Right::EditOwnVariant),
        ],
    );
    let watcher = desk.join("watcher", vec![allow(Right::ReadProject)]);
    let clips = clips(&desk.document());
    let versions = ["calm", "bright", "wild"].map(|name| builder.branch(name));

    let is_over = AtomicBool::new(false);
    let looks = std::thread::scope(|threads| {
        let watching = threads.spawn(|| watch(&watcher, &is_over));
        let mut hands = Vec::new();
        hands.push(threads.spawn(|| {
            for step in 1..=STEPS {
                let key = format!("cut {step}");
                let at = f64::from(step) * 0.1;
                until_done(&window, MAIN, &key, &[split(&clips[0], 1.4 - at)]);
            }
        }));
        hands.push(threads.spawn(|| {
            for step in 1..=STEPS {
                let key = format!("paint {step}");
                until_done(&painter, MAIN, &key, &[fade(&clips[1], f64::from(step))]);
            }
            until_done(&painter, MAIN, "blur", &[colour(&clips[1], 4.0)]);
        }));
        for (number, variant) in versions.into_iter().enumerate() {
            let (builder, clips) = (&builder, &clips);
            hands.push(threads.spawn(move || {
                for step in 1..=STEPS {
                    let key = format!("build {number}/{step}");
                    let angle = f64::from(step) + 100.0 * number as f64;
                    until_done(builder, variant, &key, &[turn(&clips[2], angle)]);
                }
            }));
        }
        for hand in hands {
            hand.join().unwrap();
        }
        is_over.store(true, Ordering::Relaxed);
        watching.join().unwrap()
    });
    assert!(looks > 0);

    // Каждый сделал своё и не задел соседа.
    assert_eq!(window.opacity(&clips[1]), f64::from(STEPS));
    let cuts = desk.document().tracks()[0].clips().len();
    assert!(cuts > STEPS as usize, "{cuts}");
    for (number, variant) in versions.into_iter().enumerate() {
        let found = watcher.compared(variant);
        let theirs: Vec<_> = found
            .iter()
            .filter(|(side, _, _)| *side == Side::Theirs)
            .collect();
        assert_eq!(theirs.len(), 1, "{found:?}");
        assert_eq!(theirs[0].1, clips[2]);
        let angle = watcher.look_in(variant, &clips[2])["rotation"].clone();
        assert_eq!(angle, json!(f64::from(STEPS) + 100.0 * number as f64));
    }

    // Намеренный спор: человек и второй вариант повернули один клип. Помощник принять не вправе, а владельцу названо, что с чем
    // спорит.
    let [_, bright, _] = versions;
    until_done(&window, MAIN, "by hand", &[turn(&clips[2], 7.0)]);
    until_done(&builder, bright, "more", &[fade(&clips[2], 55.0)]);
    let refused = builder.accept("take", &everything_of(bright)).unwrap_err();
    assert_eq!(refused.missing_right, Some(Right::Merge));
    window.choose("show", bright).unwrap();
    let held = window.accept("take", &everything_of(bright)).unwrap_err();
    assert_eq!(held.code, RefusalCode::Conflict);
    let [dispute] = held.conflicts.as_slice() else {
        panic!("{held:?}");
    };
    assert_eq!(dispute.object.to_string(), clips[2]);
    assert_eq!(dispute.current, Some(json!({ "look.rotation": 7.0 })));
    assert_eq!(dispute.proposed, Some(json!({ "look.rotation": 112.0 })));
    assert_eq!(dispute.changed.clone().unwrap().by, Some(window.id()));

    // Принимает третий, которому доверили. Связь рвётся в тот миг, когда принятие выходит; он возвращается и повторяет.
    let mut rights = edits.map(allow).to_vec();
    rights.push(allow(Right::Merge));
    let judge = desk.join("judge", rights);
    let work = AcceptWork {
        choice: Choice::Except(vec![property(bright, &clips[2], "look.rotation")]),
        ..everything_of(bright)
    };
    let before = window.revision_of(MAIN);
    let first = std::thread::scope(|threads| {
        let (clock, client, work) = (desk.clock.clone(), judge.clone(), work.clone());
        let running = threads.spawn(move || {
            clock.stop_me_before_entry(3);
            client.accept("best", &work)
        });
        let stopped = desk.clock.wait_until_stopped();
        desk.session.disconnect(judge.link);
        drop(stopped);
        running.join().unwrap()
    });
    let back = judge.returns("judge");
    let again = back.accept("best", &work).unwrap();
    assert_eq!(first.unwrap().receipt.revision, again.receipt.revision);
    assert!(again.receipt.repeated);
    assert!(again.receipt.revision > before);
    assert_eq!(window.revision_of(MAIN), again.receipt.revision, "один раз");
    assert_eq!(window.look_in(MAIN, &clips[2])["rotation"], json!(7.0));
    assert_eq!(window.look_in(MAIN, &clips[2])["opacity"], json!(55.0));
    let taken = &window.past(MAIN)[0];
    assert_eq!(
        (taken.client, taken.from_variant),
        (Some(judge.id()), Some(bright))
    );
    // Спорное осталось спором, а не пропало.
    let left = window.compared(bright);
    assert_eq!(left[0].0, Side::Dispute, "{left:?}");

    // Всё это переживает файл: ветки, показанная и спор между ними.
    let folder = Folder::new("workshop");
    let path = folder.place().join("film.fcreator");
    let begin = desk.host.begin_save(SaveTarget::OwnFile, Cause::kernel());
    let begin = begin.unwrap();
    let record = ProjectRecord::of_project(&begin.snapshot, begin.identity);
    let record = record.with_variants(&begin.variants);
    let saved = save_document(record, &path, &AtomicProjectWriter::new()).unwrap();
    desk.host.complete_save(begin.ticket, saved.written_at);
    let loaded = load_document(&path).unwrap();
    let opened = Opened {
        document: loaded.document,
        origin: DocumentOrigin::File {
            written_at: loaded.written_at,
            identity: loaded.identity,
        },
        variants: loaded.variants,
    };
    let next = Desk::opening(opened, settings(), |ports| ports);
    assert_eq!(next.document(), desk.document());
    let after = next.owner();
    assert_eq!(after.situation().variant, bright);
    assert_eq!(after.compared(bright), left);
    assert_eq!(after.list().len(), 4);
}

/// Двое принимают две ветки разом, а третий правит главную. Ничего не потеряно и ничего не применено дважды.
#[test]
fn acceptances_do_not_race() {
    let desk = Desk::new();
    let window = desk.owner();
    let clips = clips(&desk.document());
    let hands = ["ann", "bob"].map(|name| {
        let client = desk.editor(name);
        let variant = client.branch(name);
        (client, variant)
    });
    let start = window.revision_of(MAIN);
    const ROUNDS: u32 = 10;
    std::thread::scope(|threads| {
        for (at, (client, variant)) in hands.iter().enumerate() {
            let clip = &clips[at];
            threads.spawn(move || {
                for round in 1..=ROUNDS {
                    let key = format!("{variant}/{round}");
                    let commands = [turn(clip, f64::from(round))];
                    until_done(client, *variant, &key, &commands);
                    let work = only(*variant, vec![object(clip)]);
                    let key = format!("accept {key}");
                    let done = client.accept(&key, &work).unwrap();
                    let again = client.accept(&key, &work).unwrap();
                    assert_eq!(again.receipt.revision, done.receipt.revision);
                }
            });
        }
        let (window, clip) = (&window, &clips[2]);
        threads.spawn(move || {
            for round in 1..=ROUNDS {
                let key = format!("own {round}");
                until_done(window, MAIN, &key, &[fade(clip, f64::from(round))]);
            }
        });
    });
    for clip in &clips[..2] {
        let look = window.look_in(MAIN, clip);
        assert_eq!(look["rotation"], json!(f64::from(ROUNDS)));
    }
    assert_eq!(window.opacity(&clips[2]), f64::from(ROUNDS));
    let edits = window.past(MAIN);
    assert_eq!(edits.len(), 3 * ROUNDS as usize);
    let first = edits.last().unwrap().revision;
    assert!(first > start);
    for (client, variant) in &hands {
        let found = client.compared(*variant);
        assert!(
            found.iter().all(|(side, _, _)| *side == Side::Ours),
            "{found:?}"
        );
        // Отмена снимает своё последнее принятие, а не чужое.
        client.undo_in(MAIN, "undo").unwrap();
    }
    for clip in &clips[..2] {
        let look = window.look_in(MAIN, clip);
        assert_eq!(look["rotation"], json!(f64::from(ROUNDS - 1)));
    }
}
