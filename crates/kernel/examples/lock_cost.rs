//! Сколько держат замок сессии, пока восемь клиентов и окно работают над монтажом из трёх тысяч клипов, и растёт ли это время
//! вместе с размером одной правки.
//!
//! ```text
//! cargo run --release -p kernel --example lock_cost
//! ```
//!
//! Считает сама сессия ([`Host::lock_cost`]): от входа до выхода, вместе со всем, что следует из сделанного.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]
#[path = "../tests/common/mod.rs"]
mod common;

use common::{
    Dice,
    desk::{Client, Desk, clips, command, fade, package, settings, turn},
};
use document::model::{
    fixtures::{Fixture, FixtureId},
    project::Place,
};
use kernel::*;
use protocol::*;
use std::{
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Instant,
};

const CLIENTS: u64 = 8;
const STEPS: u64 = 400;

fn main() {
    work_together();
    grow_the_edit();
}

fn big_desk(settings: Settings) -> Desk {
    let film = Fixture::load(FixtureId::ManyClips).into_project();
    Desk::on(film, settings, |ports| Ports {
        clock: Arc::new(SystemClock::started_now()),
        ..ports
    })
}

fn work_together() {
    let mut settings = settings();
    settings.hub.clients.guests = 20;
    // Обычная очередь новостей и полная история: ровно столько, сколько бывает у человека.
    settings.hub.events.waiting = NonZeroUsize::new(1024).unwrap();
    let started = Instant::now();
    let desk = big_desk(settings);
    println!("проект открыт за {:.1?}", started.elapsed());
    let clips = clips(&desk.document());
    println!("клипов с картинкой: {}", clips.len());
    let done = Counts::default();
    let started = Instant::now();
    thread::scope(|threads| {
        for at in 0..CLIENTS {
            let client = desk.editor(&format!("client-{at}"));
            client.listen(&[Topic::Document, Topic::Clients]);
            let (clips, done) = (&clips, &done);
            threads.spawn(move || work(&client, clips, done, at));
        }
        threads.spawn(|| watch_in_the_window(&desk, &done));
    });
    let took = started.elapsed();
    let cost = desk.host.lock_cost();
    let count = |own: &AtomicU64| own.load(Ordering::Relaxed);
    println!(
        "за {took:.1?}: правок {}, споров {}, отмен {}, жестов {}, чтений {}, взглядов окна {}",
        count(&done.edits),
        count(&done.disputes),
        count(&done.undone),
        count(&done.gestures),
        count(&done.reads),
        count(&done.views),
    );
    println!(
        "замок: {} раз, в среднем {:.1?}, дольше всего {:.1?}, занят {:.1}% времени",
        cost.times,
        cost.total.div_f64(cost.times as f64),
        cost.longest,
        100.0 * cost.total.as_secs_f64() / took.as_secs_f64(),
    );
    for share in [0.5, 0.9, 0.99, 0.999] {
        println!("{:.1}% раз — меньше {:?}", share * 100.0, cost.bound(share));
    }
}

/// Одно и то же над одним клипом и над тысячами: сколько замок держали за всё дело и в самый долгий раз.
fn grow_the_edit() {
    println!("клипов в правке: всего под замком за дело / дольше всего за раз");
    for count in [1, 30, 300, 3000] {
        let mut told = Vec::new();
        for (name, deed) in DEEDS {
            let costs = (0..ROUNDS).map(|_| cost_of(deed, count));
            // Лучший из нескольких раз: остальное добавили соседи по процессору.
            let best = costs.min_by_key(|cost| cost.total).unwrap_or_default();
            told.push(format!("{name} {:.1?} / {:.1?}", best.total, best.longest));
        }
        println!("{count:>5}: {}", told.join(", "));
    }
}

const ROUNDS: usize = 5;

type Deed = fn(&Desk, &Client, &Edit);

const DEEDS: [(&str, Deed); 5] = [
    ("правка", |_, client, edit| {
        client.edit(edit.clone()).unwrap();
    }),
    ("правка с повтором", |_, client, edit| {
        client.edit(edit.clone()).unwrap();
        client.edit(edit.clone()).unwrap();
    }),
    ("правка с отменой", |_, client, edit| {
        let done = client.edit(edit.clone()).unwrap();
        client.undo("undo", done.revision).unwrap();
    }),
    ("жест", |_, client, edit| {
        client.begin(1).unwrap();
        client.show(1, 1, edit.commands.clone()).unwrap();
        client.commit(1, 1, "commit").unwrap();
    }),
    (
        "пересчитанный жест",
        |desk, client, edit| {
            client.begin(1).unwrap();
            client.show(1, 1, edit.commands.clone()).unwrap();
            let clip = clips(&desk.document())[0].clone();
            let owner = desk.owner();
            owner.send("turn", vec![turn(&clip, 7.0)]).unwrap();
            client.commit(1, 1, "blind").unwrap_err();
            client.commit(1, 1, "seen").unwrap();
        },
    ),
];

/// Чего одно дело стоило замку. Стол каждый раз новый: самый долгий раз сессия помнит с начала.
fn cost_of(deed: Deed, count: usize) -> LockCost {
    let desk = big_desk(settings());
    let client = desk.editor("client");
    client.listen(&[Topic::Document, Topic::Clients]);
    let some: Vec<_> = clips(&desk.document()).into_iter().take(count).collect();
    let input = serde_json::json!({ "clips": some, "enabled": false, "links": "ignore_links" });
    let commands = vec![command("clip.set_enabled", input)];
    let edit = package("edit", desk.revision(), commands);
    let before = desk.host.lock_cost();
    deed(&desk, &client, &edit);
    let after = desk.host.lock_cost();
    LockCost {
        total: after.total - before.total,
        times: after.times - before.times,
        ..after
    }
}

#[derive(Default)]
struct Counts {
    edits: AtomicU64,
    disputes: AtomicU64,
    undone: AtomicU64,
    gestures: AtomicU64,
    reads: AtomicU64,
    views: AtomicU64,
}

fn add(count: &AtomicU64) {
    count.fetch_add(1, Ordering::Relaxed);
}

fn work(client: &Client, clips: &[String], done: &Counts, seed: u64) {
    let mut dice = Dice::new(seed + 1);
    for step in 0..STEPS {
        let clip = &clips[usize::try_from(dice.below(200)).unwrap()];
        let value = dice.below(100) as f64;
        match dice.below(10) {
            0..=5 => {
                let edit = package(
                    &format!("{seed}-{step}"),
                    client.revision(),
                    vec![fade(clip, value)],
                );
                let count = match client.edit(edit) {
                    Ok(_) => &done.edits,
                    Err(_) => &done.disputes,
                };
                add(count);
            }
            6 => {
                if client
                    .undo(&format!("{seed}-{step}"), client.revision())
                    .is_ok()
                {
                    add(&done.undone);
                }
            }
            7..=8 => {
                client.begin(step).unwrap();
                for number in 1..=5 {
                    let _ = client.show(step, number, vec![turn(clip, number as f64)]);
                }
                if client.commit(step, 5, &format!("{seed}-{step}")).is_ok() {
                    add(&done.gestures);
                }
                let gesture = GestureId(step);
                client.ask(Request::Gesture(GestureStep::Cancel { gesture }));
            }
            _ => {
                client.read("track.list", serde_json::json!({})).unwrap();
                add(&done.reads);
            }
        }
        client.hear();
    }
}

/// Окно смотрит на документ каждый кадр, а иногда правит и само.
fn watch_in_the_window(desk: &Desk, done: &Counts) {
    let clip = desk.document().tracks()[0].clips()[0].id();
    for step in 0..2000 {
        desk.session.view(desk.window).unwrap();
        add(&done.views);
        if step % 20 == 0 {
            let command = document::editor::EditorCommand::SetClipsEnabled {
                clips: vec![clip],
                enabled: step % 40 == 0,
                links: document::model::project::LinkPolicy::IgnoreLinks,
            };
            let _ = desk.session.apply(desk.window, Place::MAIN, command);
        }
        thread::yield_now();
    }
}
