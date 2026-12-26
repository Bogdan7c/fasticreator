#![allow(clippy::unwrap_used)]
use super::*;
use crate::time::MediaTime;

/// Облако, у которого ручка меняется с шага `turn`.
#[derive(Debug)]
struct Changing {
    rate: [f64; 2],
    turn: u32,
    forces: usize,
}

fn calm() -> DustStep {
    DustStep {
        rate: 60.0,
        burst: 0,
        origin: DustOrigin::Point,
        place: [0.0; 2],
        sides: [0.0; 2],
        turn_degrees: 0.0,
        depth: 0.0,
        fills_view: false,
        wraps: false,
        camera: 1000.0,
        direction_degrees: 0.0,
        spread_degrees: 0.0,
        speed: 0.0,
        speed_random: 0.0,
        life: 1.0,
        life_random: 0.0,
        wind: [0.0; 2],
        drag: 0.0,
        gravity: [0.0, 0.0],
        swirl: 0.0,
        swirl_size: 100.0,
        swirl_pace: 0.0,
        forces: Vec::new(),
        outer: Vec::new(),
        meeting: None,
        lead: None,
        ride: None,
    }
}

const PULL: DustForce = DustForce {
    push: DustPush::Attract,
    place: [10.0, 20.0],
    radius: 30.0,
    strength: 40.0,
    direction_degrees: 0.0,
};

impl DustSource for Changing {
    fn plan(&self, _: Moment<'_>) -> DustPlan {
        DustPlan {
            crowd: u32::MAX,
            longest_life: 1.0,
            seed: 1,
        }
    }

    fn clock(&self, at: Moment<'_>) -> i64 {
        at.at.ticks()
    }

    fn step(&self, number: u32, _: Moment<'_>) -> DustStep {
        let is_late = number >= self.turn;
        DustStep {
            rate: self.rate[usize::from(is_late)],
            forces: vec![PULL; if is_late { self.forces } else { 0 }],
            ..calm()
        }
    }

    fn look_at(&self, _: Moment<'_>) -> DustLook {
        unreachable!("вид здесь не нужен")
    }

    fn picture_place(&self, _: Moment<'_>) -> Option<[f64; 4]> {
        None
    }

    fn listens_outside(&self) -> bool {
        false
    }
}

fn told(source: Changing, count: u32) -> History {
    let mut history = History::default();
    history.reach(&source, &mut |_, _| 0, count, MediaTime::ZERO.into());
    history
}

#[test]
fn a_change_moves_only_the_prints_after_it() {
    let still = Changing {
        rate: [60.0; 2],
        turn: 100,
        forces: 0,
    };
    let busier = Changing {
        rate: [60.0, 600.0],
        ..still
    };
    let pulled = Changing { forces: 1, ..still };
    let [still, busier, pulled] = [still, busier, pulled].map(|source| told(source, 200));
    for changed in [&busier, &pulled] {
        for count in 0..=100 {
            assert_eq!(still.print(count), changed.print(count), "{count}");
        }
        for count in 101..=200 {
            assert_ne!(still.print(count), changed.print(count), "{count}");
        }
    }
    // Записи дописывают частями, а отпечатки от этого не зависят.
    let mut slow = History::default();
    let source = Changing {
        rate: [60.0, 600.0],
        turn: 100,
        forces: 0,
    };
    for count in [3, 90, 130, 200] {
        slow.reach(&source, &mut |_, _| 0, count, MediaTime::ZERO.into());
    }
    assert_eq!(slow.print(200), busier.print(200));
}

#[test]
fn births_follow_the_rate_without_losing_fractions() {
    // Семь частиц в секунду — это меньше одной на шаг.
    let source = Changing {
        rate: [7.0, 600.0],
        turn: 600,
        forces: 0,
    };
    let history = told(source, 660);
    assert_eq!(history.born_by(0), 0);
    assert!((69..=70).contains(&history.born_by(600)));
    assert!((669..=670).contains(&history.born_by(660)));
    let births = (1..=660).map(|count| history.born_by(count) - history.born_by(count - 1));
    assert!(
        births.take(600).all(|born| born <= 1),
        "по одной, без сгустков"
    );
}

#[test]
fn the_card_gets_the_forces_of_every_step() {
    let source = Changing {
        rate: [60.0; 2],
        turn: 5,
        forces: MOST_FORCES + 3,
    };
    let (steps, numbers) = told(source, 10).told(3, 8);
    let acting: Vec<_> = steps.iter().map(ToldStep::acting).collect();
    // Лишние силы не ломают запись, а в буфере всегда что-то есть.
    let most = MOST_FORCES as u32;
    assert_eq!(acting, [0, 0, most, most, most]);
    assert_eq!(numbers.len(), 1);
}

#[test]
fn clock_counts_whole_steps_and_the_rest() {
    let steady = Changing {
        rate: [60.0; 2],
        turn: 0,
        forces: 0,
    };
    let content = DustContent::new(steady, DustNeighbours::default());
    let clock = content.clock(MediaTime::from_secs_f64(1.0 + 1.0 / 120.0).into());
    assert_eq!(clock.step, 60);
    assert!((clock.ahead - 1.0 / 120.0).abs() < 1e-9);
    assert_eq!(content.plan(MediaTime::ZERO.into()).crowd, MOST_GRAINS);
}
