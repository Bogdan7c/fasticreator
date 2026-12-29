//! Чего стоит рабочая ветка проекта из трёх тысяч клипов: сколько она занимает памяти, сколько считаются сравнение, принятие и
//! отмена и сколько из этого времени держат замок.
//!
//! ```text
//! cargo run --release -p kernel --example variant_cost
//! ```
//!
//! И сколько собирают файл проекта, у которого веток много: пока собирают, на диск ещё ничего не легло.
//!
//! Память считает распределитель программы: всё взятое минус всё отданное.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]
#[path = "../tests/common/mod.rs"]
mod common;

use common::{
    branch::everything_of,
    desk::{Client, Desk, clips, fade, settings, turn},
};
use document::{
    model::fixtures::{Fixture, FixtureId},
    project_file::{ProjectRecord, encode},
};
use kernel::*;
use protocol::*;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicIsize, Ordering},
    },
    time::{Duration, Instant},
};

static HELD: AtomicIsize = AtomicIsize::new(0);

struct Weighing;

fn note(bytes: usize, sign: isize) {
    HELD.fetch_add(sign * bytes.cast_signed(), Ordering::Relaxed);
}

// SAFETY: вся работа отдана системному распределителю, счётчик памяти не касается.
unsafe impl GlobalAlloc for Weighing {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size(), 1);
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        note(layout.size(), -1);
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Weighing = Weighing;

fn held() -> isize {
    HELD.load(Ordering::Relaxed)
}

fn main() {
    println!("правок в ветке: память ветки, время (из него под замком)");
    for edited in [0, 1, 30, 300, 3000] {
        measure(edited);
    }
    println!(
        "снять старый приём, после которого другой принял и забыл столько раз: время (под замком)"
    );
    for later in [10, 100, 1000] {
        measure_an_old_acceptance(later);
    }
    println!(
        "один принял и замолчал, другой принял ещё {LATER} раз по столько клипов: память (без него)"
    );
    for each in [1, 30, 300] {
        measure_a_silent_author(each);
    }
    println!("файл с {MANY} ветками, тронуто клипов в каждой: вес, сколько собирали");
    for edited in [0, 30, 300, 3000] {
        measure_the_file(edited);
    }
}

/// Столько состояний помнят у каждого автора, пока меряют старый приём.
const SHORT_MEMORY: NonZeroUsize = NonZeroUsize::new(5).unwrap();

fn measure_an_old_acceptance(later: usize) {
    let desk = big_desk(SHORT_MEMORY);
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let all = clips(&desk.document());
    let made = ann.branch("long");
    let take = |client: &Client, key: usize| {
        let work = vec![fade(&all[key], 40.0)];
        ann.send_in(made, &format!("work {key}"), work).unwrap();
        let key = format!("accept {key}");
        client.accept(&key, &everything_of(made)).unwrap();
    };
    take(&ann, 0);
    (1..=later).for_each(|key| take(&window, key));
    let (_, undoing) = timed(&desk, || ann.undo_in(VariantId::MAIN, "undo").unwrap());
    println!("{later:>5}: {undoing}");
}

/// Столько раз принимают после того, кто замолчал.
const LATER: usize = 1000;

fn measure_a_silent_author(each: usize) {
    let [alone, beside] = [false, true].map(|is_silent_there| {
        // Память — какая у человека обычно: историю держит в своём пределе и она.
        let desk = big_desk(settings().history.states);
        let (ann, window) = (desk.editor("ann"), desk.owner());
        let all = clips(&desk.document());
        let made = ann.branch("long");
        if is_silent_there {
            let last = &all[all.len() - 1];
            ann.send_in(made, "first", vec![fade(last, 40.0)]).unwrap();
            ann.accept("first accept", &everything_of(made)).unwrap();
        }
        let before = held();
        for round in 0..LATER {
            let some = &all[round % 100..round % 100 + each];
            let work = turned(some, 1.0 + round as f64 / 10.0);
            ann.send_in(made, &format!("work {round}"), work).unwrap();
            let key = format!("accept {round}");
            window.accept(&key, &everything_of(made)).unwrap();
        }
        (held() - before) as f64 / f64::from(1 << 20)
    });
    println!("{each:>5}: {beside:.1} МБ ({alone:.1})");
}

/// Столько веток у проекта, чей файл меряют.
const MANY: usize = 32;

/// Собирает файл пять раз и называет среднее по величине.
fn measure_the_file(edited: usize) {
    let desk = big_desk(settings().history.states);
    let client = desk.owner();
    let all = clips(&desk.document());
    for number in 0..MANY {
        let made = client.branch(&format!("branch {number}"));
        if edited > 0 {
            let some = &all[..edited.min(all.len())];
            let work = turned(some, 7.0 + number as f64);
            let key = format!("work {number}");
            client.send_in(made, &key, work).unwrap();
        }
    }
    let mut took = [Duration::ZERO; 5];
    let mut bytes = 0;
    for took in &mut took {
        let started = Instant::now();
        bytes = file_of(&desk, true);
        *took = started.elapsed();
    }
    took.sort_unstable();
    println!("{edited:>5}: {} КБ, {:.0?}", bytes / 1024, took[2]);
}

fn big_desk(states: NonZeroUsize) -> Desk {
    let film = Fixture::load(FixtureId::ManyClips).into_project();
    let mut roomy = settings();
    roomy.history.states = states;
    roomy.session.commands_in_edit = 10_000;
    roomy.session.variants = MANY;
    Desk::on(film, roomy, |ports| Ports {
        clock: Arc::new(SystemClock::started_now()),
        ..ports
    })
}

/// Сколько длилось дело и сколько из этого держали замок.
fn timed<T>(desk: &Desk, deed: impl FnOnce() -> T) -> (T, String) {
    let before = desk.host.lock_cost().total;
    let started = Instant::now();
    let done = deed();
    let took = started.elapsed();
    let locked: Duration = desk.host.lock_cost().total - before;
    (done, format!("{took:.2?} ({locked:.1?})"))
}

fn turned(clips: &[String], by: f64) -> Vec<Command> {
    clips.iter().map(|clip| turn(clip, by)).collect()
}

fn measure(edited: usize) {
    let desk = big_desk(settings().history.states);
    let client = desk.owner();
    let all = clips(&desk.document());
    let some = &all[..edited.min(all.len())];
    // Знания и чтения прогреты: дальше растёт только то, что принесла ветка.
    client.list();
    let before = held();
    let (made, making) = timed(&desk, || client.branch("first"));
    let empty = held() - before;
    if edited == 0 {
        let more = held();
        for number in 0..9 {
            client.branch(&format!("more-{number}"));
        }
        let each = (held() - more) / 9;
        println!("пустая ветка: {empty} Б, следующие по {each} Б, завести — {making}");
        let (alone, together) = (file_of(&desk, false), file_of(&desk, true));
        println!(
            "файл без веток {alone} Б, десять пустых прибавили {} Б",
            together - alone
        );
        return;
    }
    client.send_in(made, "work", turned(some, 7.0)).unwrap();
    let worked = held() - before;
    // Главная тем временем тоже правлена: сравнивать есть что с обеих сторон.
    let last = &all[all.len() - 1];
    client.send("own", vec![fade(last, 50.0)]).unwrap();
    let (found, comparing) = timed(&desk, || {
        let how = CompareVariants::default();
        desk.session.compare_variants(desk.window, made, &how)
    });
    let found = found.unwrap().differences.len();
    let (_, accepting) = timed(&desk, || {
        let work = everything_of(made);
        desk.session.accept_work(desk.window, &work).unwrap()
    });
    let (past, reading) = timed(&desk, || {
        desk.session.past_of(desk.window, VariantId::MAIN).unwrap()
    });
    let (_, reverting) = timed(&desk, || {
        let work = RevertWork {
            variant: VariantId::MAIN,
            edit: past[0].revision,
            reach: Reach::ThisEdit,
            mode: EditMode::Apply,
        };
        desk.session.revert_work(desk.window, work).unwrap()
    });
    println!(
        "{edited:>5}: {:.1} КБ; сравнить {comparing}, отличий {found}; принять {accepting}; история {reading}; отменить {reverting}",
        worked as f64 / 1024.0
    );
}

/// Сколько байт занимает проект в файле.
fn file_of(desk: &Desk, with_branches: bool) -> usize {
    let whole = desk.host.work().0;
    let record = ProjectRecord::of_project(&whole.document, None);
    let record = if with_branches {
        record.with_variants(&whole.variants)
    } else {
        record
    };
    encode(record).unwrap().len()
}
