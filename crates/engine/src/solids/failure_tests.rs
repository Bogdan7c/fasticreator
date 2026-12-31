//! Расчёт сорвался: какому времени после этого верить нельзя.
#![allow(clippy::unwrap_used)]
use super::{
    on_purpose,
    tests::{Stage, range, seconds},
    track::REEL_STEPS,
    works::SolidsWorks,
};
use crate::model::{
    physics::{Bodies, Physics, PhysicsRole},
    project::{ClipSpec, PHYSICS_STEPS},
    time::Time,
};
use media_engine::test_support::gpu;
use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(20);

/// Буква падает с первой до седьмой секунды, а её мир срывается на шаге `breaks_at`.
fn broken(works: SolidsWorks, breaks_at: usize) -> Arc<dyn Bodies> {
    let mut stage = Stage::new();
    stage.works = works;
    let name = on_purpose::named(breaks_at);
    let letter = ClipSpec::text(&name, "o", range(1.0, 7.0));
    let letter = letter.with_physics(Physics::new(PhysicsRole::Solid));
    let letter = stage.put(letter, [0.0, -300.0]);
    let bodies = stage.plan().bodies().unwrap();
    // Удары ждут весь расчёт, чем бы он ни кончился.
    bodies.strikes_of(letter, range(1.0, 7.0));
    bodies
}

fn works(room: u64) -> SolidsWorks {
    SolidsWorks::within(room, gpu(), Arc::new(|| {})).unwrap()
}

fn lost_by(bodies: &Arc<dyn Bodies>) -> Option<Range<Time>> {
    bodies.broken().map(|broken| broken.over)
}

/// Ждёт, пока потерянное время станет таким: ленту прибирает поток расчёта.
fn wait_for(bodies: &Arc<dyn Bodies>, is_it: impl Fn(&Range<Time>) -> bool) -> Range<Time> {
    let started = Instant::now();
    loop {
        if let Some(lost) = lost_by(bodies).filter(&is_it) {
            return lost;
        }
        assert!(started.elapsed() < PATIENCE, "{:?}", lost_by(bodies));
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Посчитанному верить можно, а дальше — нет, и до конца. Тела не собрались вовсе — нельзя всему времени, пока буква на экране.
#[test]
fn what_was_counted_before_the_break_still_holds() {
    let bodies = broken(works(u64::MAX), PHYSICS_STEPS as usize);
    let lost = wait_for(&bodies, |_| true);
    assert_eq!(lost.end, bodies.readiness().unwrap().end);
    // Мир начинается на шаг раньше самой буквы, а считают шаги порциями: последняя могла и перешагнуть названный.
    let earliest = seconds(2.0 - 1.0 / PHYSICS_STEPS as f64);
    assert!((earliest..seconds(4.0)).contains(&lost.start), "{lost:?}");

    let bodies = broken(works(u64::MAX), 0);
    let lost = wait_for(&bodies, |_| true);
    assert_eq!(lost, seconds(1.0)..seconds(7.0));
}

/// Ленте не хватило места, и её начало выбросили уже после сбоя. Вернуть его некому, и верить ему тоже нельзя.
#[test]
fn a_reel_thrown_out_after_the_break_is_lost_too() {
    let breaks_at = REEL_STEPS * 5;
    let bodies = broken(works(1), breaks_at);
    let far = seconds(1.0 + (breaks_at - REEL_STEPS) as f64 / PHYSICS_STEPS as f64);
    wait_for(&bodies, |lost| lost.start < far);
}
