//! Мастерская: человек режет дорожку, один помощник красит, другой собирает три варианта в трёх ветках, третий читает кадры и
//! телеметрию. Все сразу, каждый в своём потоке. Потом варианты сравнивают, лучший принимают, а намеренный спор и обрыв связи посреди
//! подтверждения ничего не портят.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    branch::{everything_of, object, only, property},
    desk::{Client, Desk, MAIN, clips, command, fade, film, settings, turn},
    folder::Folder,
    sight::{Glimpse, Sight, frame_of, telemetry},
};
use document::{
    editor::{DocumentOrigin, SaveTarget},
    project_file::{AtomicProjectWriter, ProjectRecord, load_document, save_document},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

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

/// Что видел тот, кто только смотрит.
#[derive(Default)]
struct Watched {
    /// Кадры и числа главной.
    main: Vec<Glimpse>,
    telemetry: Vec<Glimpse>,
    branch_frames: usize,
}

/// Читает кадры, числа и ветки, пока идёт чужая работа, и ещё раз после неё. Прочитанное сходится само с собой: ветки не
/// показывают чужого, версии идут вперёд. `seen` — самая новая версия главной, чей кадр он уже видел. В ветках только
/// поворачивают, поэтому их кадр — `start`, что бы ни делали с главной.
fn watch(client: &Client, start: Glimpse, is_over: &AtomicBool, seen: &AtomicU64) -> Watched {
    let mut watched = Watched::default();
    let mut last = std::collections::BTreeMap::new();
    loop {
        let is_last = is_over.load(Ordering::SeqCst);
        let frame = frame_of(client, MAIN);
        watched.main.push(frame);
        seen.fetch_max(frame.revision.0, Ordering::SeqCst);
        watched.telemetry.push(telemetry(client));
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
                let own = frame_of(client, variant.id);
                assert!(own.revision >= variant.revision, "{own:?}");
                assert_eq!((own.pieces, own.opacity), (start.pieces, start.opacity));
                watched.branch_frames += 1;
            }
        }
        if is_last {
            return watched;
        }
    }
}

/// Каждый снимок обязан показывать ровно документ своей версии: разрезы и покраски, вышедшие не позже неё, и ничего новее.
fn assert_consistent(glimpses: &[Glimpse], start: u32, cuts: &[Revision], paints: &[Revision]) {
    for glimpse in glimpses {
        let by_then = |made: &[Revision]| made.iter().filter(|at| **at <= glimpse.revision).count();
        assert_eq!(glimpse.pieces, start + by_then(cuts) as u32, "{glimpse:?}");
        let painted = match by_then(paints) {
            0 => 100.0,
            step => step as f32,
        };
        assert_eq!(glimpse.opacity, painted, "{glimpse:?}");
    }
}

#[test]
fn four_hands_and_three_versions_of_a_film() {
    let [cut, painted, _] = [0, 1, 2].map(|at| clips(&film())[at].clone());
    let sight = Arc::new(Sight { cut, painted });
    let desk = Desk::on(film(), settings(), |own| Ports {
        resources: sight.clone(),
        readings: sight,
        ..own
    });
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
    let seeing = [Right::ReadProject, Right::ReadFrames, Right::ReadTelemetry];
    let watcher = desk.join("watcher", seeing.map(allow).to_vec());
    let clips = clips(&desk.document());
    let start = frame_of(&watcher, MAIN);
    let versions = ["calm", "bright", "wild"].map(|name| builder.branch(name));

    let (is_over, seen) = (AtomicBool::new(false), AtomicU64::new(0));
    let (cuts, paints, watched) = std::thread::scope(|threads| {
        let watching = threads.spawn(|| watch(&watcher, start, &is_over, &seen));
        let cutting = threads.spawn(|| {
            let mut cuts = Vec::new();
            for step in 1..=STEPS {
                let key = format!("cut {step}");
                let at = f64::from(step) * 0.1;
                let receipt = until_done(&window, MAIN, &key, &[split(&clips[0], 1.4 - at)]);
                cuts.push(receipt.revision);
                if step == STEPS / 2 {
                    // Дальше режут не раньше, чем смотрящий увидел эту версию: так он точно читает посреди работы.
                    let deadline = Instant::now() + Duration::from_secs(60);
                    while seen.load(Ordering::SeqCst) < receipt.revision.0 {
                        assert!(Instant::now() < deadline, "смотрящий не успевает");
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
            }
            cuts
        });
        let painting = threads.spawn(|| {
            let mut paints = Vec::new();
            for step in 1..=STEPS {
                let key = format!("paint {step}");
                let fade = [fade(&clips[1], f64::from(step))];
                paints.push(until_done(&painter, MAIN, &key, &fade).revision);
            }
            until_done(&painter, MAIN, "blur", &[colour(&clips[1], 4.0)]);
            paints
        });
        let building: Vec<_> = versions
            .into_iter()
            .enumerate()
            .map(|(number, variant)| {
                let (builder, clips) = (&builder, &clips);
                threads.spawn(move || {
                    for step in 1..=STEPS {
                        let key = format!("build {number}/{step}");
                        let angle = f64::from(step) + 100.0 * number as f64;
                        until_done(builder, variant, &key, &[turn(&clips[2], angle)]);
                    }
                })
            })
            .collect();
        let cuts = cutting.join().unwrap();
        let paints = painting.join().unwrap();
        for hand in building {
            hand.join().unwrap();
        }
        is_over.store(true, Ordering::SeqCst);
        (cuts, paints, watching.join().unwrap())
    });
    // Кадры и числа читались посреди работы, и каждый снимок согласован со своей версией.
    assert!(watched.branch_frames > 0);
    let is_between = |glimpse: &Glimpse| {
        glimpse.revision > start.revision && glimpse.revision < *cuts.last().unwrap()
    };
    assert!(watched.main.iter().any(is_between), "{:?}", watched.main);
    assert_consistent(&watched.main, start.pieces, &cuts, &paints);
    assert_consistent(&watched.telemetry, start.pieces, &cuts, &paints);
    let last = watched.main.last().unwrap();
    assert_eq!(last.opacity, STEPS as f32);
    assert_eq!(last.pieces, start.pieces + STEPS);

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
    // Повтор после возвращения обязан нести ту же версию.
    let work = judge.looked(work);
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
        untied: loaded.untied,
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
