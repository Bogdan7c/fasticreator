//! Разрушение на настоящем Vulkan со строгой проверкой: предмет падает целым, бьётся от удара, и ничего не пропадает.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use gpu::{Gpu, Slice, Validation};
use physics::*;
use std::time::Duration;

const GRAVITY: f32 = 10.0;
/// Чем стало тело, говорит последнее число записи.
const WHOLE: f32 = 0.0;
const HELD_ON: f32 = 1.0;
const GONE: f32 = 2.0;
const FREE: f32 = 2.0;

struct Strict(Gpu);

impl Drop for Strict {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.0.wait_idle(Duration::from_secs(20)).unwrap();
            assert_eq!(self.0.complaints(), Vec::<String>::new());
        }
    }
}

fn open() -> Strict {
    Strict(
        Gpu::headless(Validation::Strict).expect("для проверки нужны Vulkan 1.3 и слой проверки"),
    )
}

/// Бьющийся предмет и, если нужен, шар, который в него летит. Земля — на нуле, ось Y смотрит вниз.
struct Scene {
    outline: Outline,
    at: [f32; 2],
    grain: Grain,
    seed: u32,
    shards: usize,
    fragile: Fragile,
    /// Держит ли предмет анимация.
    is_held: bool,
    /// Откуда и с какой скоростью летит шар.
    ball: Option<([f32; 2], [f32; 2])>,
    gravity: f32,
}

struct Played {
    /// Записи всех тел после каждого шага.
    told: Vec<Vec<[f32; 4]>>,
    states: Vec<Vec<State>>,
    cells: Vec<[f32; 4]>,
    news: Vec<News>,
}

impl Scene {
    fn pane(shards: usize) -> Self {
        Self {
            outline: Outline::Rectangle { sides: [4.0, 2.0] },
            at: [0.0, -4.0],
            grain: Grain::Glass,
            seed: 1,
            shards,
            fragile: Fragile {
                strength: 4.0,
                breaks_off: 1.0,
                burst: 0.0,
            },
            is_held: false,
            ball: None,
            gravity: GRAVITY,
        }
    }

    const fn ball_body(&self) -> usize {
        self.shards + 1
    }

    fn solver(&self, gpu: &Gpu) -> Solver {
        let forms = [
            Form::new(&self.outline).unwrap(),
            Form::new(&Outline::Disc { radius: 0.4 }).unwrap(),
        ];
        let mut bodies = vec![Body::solid(0, 0, 0); self.shards + 1];
        bodies.push(Body::solid(1, 1, 1));
        let setup = Setup {
            forms: &forms,
            bodies: &bodies,
            brittle: &[Brittle {
                whole: 0,
                shards: 1..self.shards + 1,
                grain: self.grain,
                seed: self.seed,
            }],
            ..Default::default()
        };
        Solver::new(&Programs::build(gpu).unwrap(), &setup).unwrap()
    }

    fn step(&self, number: usize) -> Step {
        let released = |place: [f32; 2], launch: [f32; 2]| match number {
            0 => Motion::Released {
                from: Hold { place, turn: 0.0 },
                how: Release::AtRest,
                launch: [launch[0], launch[1], 0.0],
            },
            _ => Motion::Free,
        };
        let stands = Hold {
            place: self.at,
            turn: 0.0,
        };
        let moment = |motion, fragile| Moment {
            motion,
            edges: [true, false, false, false],
            sizes: [1.0; 2],
            turns: Turns::Freely,
            friction: 0.5,
            bounce: 0.2,
            weight: 1.0,
            windage: 1.0,
            thickness: 0.0,
            frame: [Hold::default(); 2],
            living: None,
            fragile,
        };
        let whole = if self.is_held {
            Motion::Held {
                from: stands,
                to: stands,
            }
        } else {
            released(self.at, [0.0; 2])
        };
        let ball = self
            .ball
            .map_or(Motion::Absent, |(place, launch)| released(place, launch));
        Step {
            gravity: [0.0, self.gravity],
            wind: [0.0; 2],
            drag: 0.0,
            edges: Edges {
                bottom: 0.0,
                top: -40.0,
                left: -20.0,
                right: 20.0,
            },
            forces: Vec::new(),
            swirl: [0.0; 3],
            is_stirred: false,
            moments: vec![moment(whole, Some(self.fragile)), moment(ball, None)],
            bonds: Vec::new(),
            anchors: Vec::new(),
            stuffs: Vec::new(),
            gases: Vec::new(),
            age: 0.0,
            ripples: Vec::new(),
        }
    }

    fn play(&self, gpu: &Strict, seconds: f32) -> Played {
        let gpu = &gpu.0;
        let bodies = self.shards + 2;
        let count = (seconds * STEPS_PER_SECOND as f32).round() as usize;
        let mut solver = self.solver(gpu);
        let reel = Reel::new(gpu, bodies, count, self.shards).unwrap();
        let (mut kept, mut news) = (Vec::new(), Vec::new());
        for number in 0..count {
            let batch = solver.run(&[self.step(number)], &reel, number).unwrap();
            news.extend(batch.wait(gpu).unwrap());
            kept.push(solver.keep().unwrap());
        }
        let states = kept.iter();
        Played {
            told: common::records_of(gpu, &reel, count),
            states: states
                .map(|kept| common::states_of(gpu, kept, bodies))
                .collect(),
            cells: cells_of(gpu, &reel),
            news,
        }
    }
}

fn cells_of(gpu: &Gpu, reel: &Reel) -> Vec<[f32; 4]> {
    let buffer = reel.cells().unwrap();
    let mut work = gpu.computation().unwrap();
    let copy = work.download(Slice { buffer, offset: 0 }, buffer.size());
    let copy = copy.unwrap();
    let submission = work.submit().unwrap();
    let bytes = copy.read(gpu, submission, Duration::from_secs(20)).unwrap();
    bytemuck::allocation::pod_collect_to_vec(bytes)
}

impl Played {
    /// Шаг, на котором предмет треснул.
    fn cracked_at(&self) -> Option<usize> {
        self.told.iter().position(|bodies| bodies[0][3] > WHOLE)
    }

    /// Углы каждого осколка, который есть, от середины целого.
    fn polygons(&self) -> Vec<Vec<[f32; 2]>> {
        let shards = self.cells.chunks(CELL_RECORDS);
        let shards = shards.filter(|cell| cell[0][3] > 0.0);
        let corners = shards.map(|cell| {
            let [x, y, sides, _] = cell[0];
            let sides = &cell[1..=sides as usize & 15];
            sides
                .iter()
                .map(|side| [side[2] + x, side[3] + y])
                .collect()
        });
        corners.collect()
    }
}

fn area_of(ring: &[[f32; 2]]) -> f32 {
    let next = ring.iter().cycle().skip(1);
    let slices = ring.iter().zip(next);
    let slices = slices.map(|([ax, ay], [bx, by])| ax * by - ay * bx);
    slices.sum::<f32>() / 2.0
}

fn far([ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> f32 {
    (ax - bx).hypot(ay - by)
}

/// Стекло падает целым, у пола разбивается всё, а клетки складываются в него без дыр и нахлёста, какой бы ни был узор.
#[test]
fn a_falling_pane_breaks_into_pieces_that_fill_it() {
    let gpu = open();
    for grain in [Grain::Glass, Grain::Stone, Grain::Wood] {
        for shards in [3, 40, 200] {
            let scene = Scene {
                grain,
                ..Scene::pane(shards)
            };
            let played = scene.play(&gpu, 1.6);
            let cracked = played.cracked_at().unwrap();
            // Три единицы вниз под тяжестью десять — это три четверти секунды.
            assert!((40..52).contains(&cracked), "{grain:?} {shards}: {cracked}");
            assert!(played.news[cracked].hits.iter().any(|hit| hit.body == 0));
            for bodies in &played.told[..cracked] {
                assert!(bodies[1..=shards].iter().all(|shard| shard[3] == WHOLE));
            }
            let last = played.told.last().unwrap();
            assert_eq!(last[0][3], GONE);
            let polygons = played.polygons();
            let free = last[1..=shards].iter().filter(|shard| shard[3] == FREE);
            assert_eq!(free.count(), polygons.len());
            assert!(
                polygons.len() * 10 >= shards * 9,
                "{grain:?}: {} из {shards}",
                polygons.len()
            );
            let whole: f32 = polygons.iter().map(|ring| area_of(ring)).sum();
            assert!((whole - 8.0).abs() < 0.02, "{grain:?} {shards}: {whole}");
            // Всё лежит на полу, ничего не провалилось и не улетело.
            for shard in last[1..=shards].iter().filter(|shard| shard[3] == FREE) {
                assert!(
                    shard[1] < 0.05 && shard[1] > -3.5 && shard[0].abs() < 9.0,
                    "{shard:?}"
                );
            }
        }
    }
}

/// Осколки встают край в край: без Burst ни один не получает скорости больше той, с какой падало стекло.
#[test]
fn pieces_do_not_explode_when_they_appear() {
    let gpu = open();
    for (burst, most) in [(0.0, 9.5), (6.0, 18.0)] {
        let mut scene = Scene::pane(60);
        scene.fragile.burst = burst;
        let played = scene.play(&gpu, 1.0);
        let cracked = played.cracked_at().unwrap();
        let speeds = |step: usize| {
            let shards = played.states[step][1..=60].iter();
            shards.map(|shard| shard.speed()[0].hypot(shard.speed()[1]))
        };
        let fastest = (cracked..cracked + 6).flat_map(speeds).fold(0.0, f32::max);
        assert!(fastest < most, "{burst}: {fastest}");
        let sideways = played.states[cracked][1..=60].iter();
        let sideways = sideways
            .map(|shard| shard.speed()[0].abs())
            .fold(0.0, f32::max);
        assert_eq!(sideways > 1.0, burst > 0.0, "{burst}: {sideways}");
    }
}

/// Слабый удар оставляет предмет целым, а лёгкий мячик бьёт слабее тяжёлого с той же скоростью.
#[test]
fn a_weak_hit_leaves_it_whole() {
    let gpu = open();
    let mut scene = Scene::pane(30);
    scene.fragile.strength = 30.0;
    assert_eq!(scene.play(&gpu, 1.5).cracked_at(), None);
    // Висит без тяжести, пока не ударят: мячик в шестнадцать раз легче и сдвинул бы его лишь на долю своей скорости.
    let mut scene = Scene::pane(30);
    (scene.gravity, scene.ball) = (0.0, Some(([-4.0, -4.0], [10.0, 0.0])));
    assert_eq!(scene.play(&gpu, 1.0).cracked_at(), None);
    scene.fragile.strength = 0.3;
    assert!(scene.play(&gpu, 1.0).cracked_at().is_some());
}

/// Окно в раме: шар пробивает в нём дыру и летит дальше, а остальное держится и на месте. Второй удар откалывает ещё.
#[test]
fn a_ball_punches_a_hole_and_flies_on() {
    let gpu = open();
    let mut scene = Scene::pane(80);
    scene.is_held = true;
    scene.gravity = 0.0;
    scene.ball = Some(([-6.0, -4.2], [14.0, 0.0]));
    // Стекло стоит ребром: шар пролетает его высоту насквозь.
    scene.outline = Outline::Rectangle { sides: [0.4, 6.0] };
    // Рама не поддаётся: стекло получает весь удар на скорости четырнадцать, хотя шар намного меньше.
    scene.fragile = Fragile {
        strength: 10.0,
        breaks_off: 0.25,
        burst: 0.0,
    };
    let played = scene.play(&gpu, 1.2);
    let cracked = played.cracked_at().unwrap();
    let last = played.told.last().unwrap();
    assert_eq!(last[0][3], HELD_ON);
    // Четверть предмета, а удар немного сильнее порога. У удара осколки мельче, поэтому считать надо не их, а площадь.
    let cells = played.cells.chunks(CELL_RECORDS);
    let knocked = cells
        .zip(&last[1..=80])
        .filter(|(_, shard)| shard[3] == FREE);
    let knocked = knocked.map(|(cell, _)| {
        let sides = cell[1..=cell[0][2] as usize & 15].iter();
        area_of(&sides.map(|side| [side[2], side[3]]).collect::<Vec<_>>())
    });
    let share = knocked.sum::<f32>() / 2.4;
    assert!((0.2..0.4).contains(&share), "{share}");
    let ball = played.states.last().unwrap()[scene.ball_body()];
    assert!(
        ball.hold().place[0] > 1.5,
        "шар остался перед стеклом: {ball:?}"
    );
    // Оставшиеся стоят там же, где стояли в целом.
    let cells = played.cells.chunks(CELL_RECORDS);
    for ([x, y, turn, fate], cell) in last[1..=80].iter().copied().zip(cells) {
        if fate == HELD_ON {
            let [own_x, own_y, ..] = cell[0];
            assert!(far([x, y], [own_x, own_y - 4.0]) < 1e-3 && turn == 0.0);
            assert!(far([x, y], [-0.2, -4.2]) > 0.3, "дыра там, куда ударили");
        }
    }
    assert!(
        played.told[cracked - 1][1..=80]
            .iter()
            .all(|shard| shard[3] == WHOLE)
    );
}

/// Угол откололся, а остальное летит одним телом вокруг своей новой середины и не разваливается.
#[test]
fn a_chipped_block_goes_on_as_one_body() {
    let gpu = open();
    let mut scene = Scene::pane(60);
    scene.grain = Grain::Stone;
    scene.fragile.breaks_off = 0.2;
    // Больше не разобьётся: второй удар слабее.
    let played = scene.play(&gpu, 2.5);
    let last = played.told.last().unwrap();
    assert_eq!(last[0][3], HELD_ON);
    let held: Vec<usize> = (1..=60)
        .filter(|shard| last[*shard][3] == HELD_ON)
        .collect();
    assert!(held.len() > 20, "{}", held.len());
    let [one, other] = [held[0], held[held.len() - 1]];
    let apart = |step: &[[f32; 4]]| {
        far(
            [step[one][0], step[one][1]],
            [step[other][0], step[other][1]],
        )
    };
    let cracked = played.cracked_at().unwrap();
    for step in &played.told[cracked..] {
        assert!((apart(step) - apart(last)).abs() < 1e-3);
    }
    // Лежит на полу, а не в нём и не над ним.
    let corners = held.iter().flat_map(|shard| {
        let cell = &played.cells[(shard - 1) * CELL_RECORDS..][..CELL_RECORDS];
        let [x, y, turn, _] = last[*shard];
        let sides = cell[1..=cell[0][2] as usize & 15].to_vec();
        sides.into_iter().map(move |[_, _, side_x, side_y]| {
            [
                x + side_x * turn.cos() - side_y * turn.sin(),
                y + side_x * turn.sin() + side_y * turn.cos(),
            ]
        })
    });
    let lowest = corners.map(|corner| corner[1]).fold(f32::MIN, f32::max);
    assert!(lowest.abs() < 0.12, "{lowest}");
}

/// Предмет с дырой: осколки весят вместе столько же, сколько он, и в дыре ничего не появляется.
#[test]
fn a_ring_breaks_only_where_it_is() {
    let gpu = open();
    let square = |half: f32| vec![[-half, -half], [half, -half], [half, half], [-half, half]];
    let mut scene = Scene::pane(50);
    scene.outline = Outline::Rings(vec![square(1.5), square(0.8)]);
    let played = scene.play(&gpu, 1.6);
    assert!(played.cracked_at().is_some());
    let middles = played
        .cells
        .chunks(CELL_RECORDS)
        .filter(|cell| cell[0][3] > 0.0);
    let middles: Vec<[f32; 2]> = middles.map(|cell| [cell[0][0], cell[0][1]]).collect();
    assert!(middles.len() > 30, "{}", middles.len());
    for [x, y] in middles {
        assert!(x.abs().max(y.abs()) > 0.7, "осколок в дыре: {x} {y}");
    }
}

/// Перемотка к любому снимку, до удара и после, даёт ту же картину до последнего знака, а другой вариант — другую.
#[test]
fn cracks_survive_a_rewind() {
    let gpu = open();
    let mut scene = Scene::pane(40);
    scene.fragile.breaks_off = 0.4;
    let count = 90;
    let steps: Vec<Step> = (0..count).map(|number| scene.step(number)).collect();
    let bodies = scene.shards + 2;
    let mut solver = scene.solver(&gpu.0);
    let whole = Reel::new(&gpu.0, bodies, count, scene.shards).unwrap();
    let mut kept = Vec::new();
    for (number, step) in steps.iter().enumerate() {
        kept.push(solver.keep().unwrap());
        solver
            .run(std::slice::from_ref(step), &whole, number)
            .unwrap();
    }
    let told = common::records_of(&gpu.0, &whole, count);
    let cells = cells_of(&gpu.0, &whole);
    assert!((40..52).contains(&told.iter().position(|step| step[0][3] > 0.0).unwrap()));
    for first in [70, 20, 0] {
        // Другой расчёт о трещинах не знает: у него есть только снимок.
        let mut other = scene.solver(&gpu.0);
        let reel = Reel::new(&gpu.0, bodies, count, scene.shards).unwrap();
        for solver in [&mut solver, &mut other] {
            solver.rewind(Some(kept[first].clone()));
            solver.run(&steps[first..], &reel, first).unwrap();
            let again = common::records_of(&gpu.0, &reel, count);
            assert_eq!(again[first..], told[first..], "с {first}");
            assert_eq!(cells_of(&gpu.0, &reel), cells);
        }
    }
    scene.seed = 2;
    assert_ne!(scene.play(&gpu, 1.0).cells, cells);
}

/// Осколкам нужны свои тела: чужие, общие и лишние расчёт не берёт.
#[test]
fn a_broken_setup_is_refused() {
    let gpu = open();
    let programs = Programs::build(&gpu.0).unwrap();
    let forms = [Form::new(&Outline::Rectangle { sides: [1.0; 2] }).unwrap()];
    let bodies = vec![Body::solid(0, 0, 0); MOST_SHARDS + 10];
    let brittle = |whole, shards| Brittle {
        whole,
        shards,
        grain: Grain::Glass,
        seed: 0,
    };
    for brittle in [
        vec![brittle(0, 0..5)],
        vec![brittle(0, 1..1)],
        vec![brittle(0, 5..999)],
        vec![brittle(0, 1..MOST_SHARDS + 2)],
        vec![brittle(0, 1..5), brittle(6, 4..6)],
    ] {
        let setup = Setup {
            forms: &forms,
            bodies: &bodies,
            brittle: &brittle,
            ..Default::default()
        };
        assert!(Solver::new(&programs, &setup).is_err(), "{brittle:?}");
    }
}

/// Сколько стоят десять секунд с бьющимся стеклом. `cargo test --release -p physics shards_cost -- --ignored --nocapture`
#[test]
#[ignore = "замер, а не проверка"]
fn shards_cost() {
    let gpu = open();
    for (shards, breaks_off) in [(50, 1.0), (200, 1.0), (200, 0.3), (256, 1.0)] {
        let mut scene = Scene::pane(shards);
        scene.fragile.breaks_off = breaks_off;
        let steps: Vec<Step> = (0..600).map(|number| scene.step(number)).collect();
        let mut solver = scene.solver(&gpu.0);
        let reel = Reel::new(&gpu.0, shards + 2, 600, shards).unwrap();
        let started = std::time::Instant::now();
        for (number, portion) in steps.chunks(5).enumerate() {
            let batch = solver.run(portion, &reel, number * 5).unwrap();
            batch.wait(&gpu.0).unwrap();
        }
        println!(
            "{shards} осколков, отколется {breaks_off}: {:?}",
            started.elapsed()
        );
    }
}
