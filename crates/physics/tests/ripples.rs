//! Круги на воде на настоящем Vulkan со строгой проверкой: бегут с названной скоростью, огибают острова, расходятся от тел.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use gpu::{Gpu, Purpose, Slice, Validation};
use physics::*;
use std::time::Duration;

/// Половины кадра в единицах расчёта.
const FRAME: [f32; 2] = [9.6, 5.4];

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

/// Тело, которое ведёт анимация: стороны, место и скорость.
#[derive(Clone, Copy)]
struct Thing {
    sides: [f32; 2],
    at: [f32; 2],
    speed: [f32; 2],
}

struct Scene {
    things: Vec<Thing>,
    ripples: Ripples,
    /// Клеток в высоте кадра.
    detail: f32,
    strangers: Vec<(usize, usize)>,
}

/// Одна капля в середину кадра на первом шаге.
fn drop() -> Ripples {
    Ripples {
        edges: [false; 4],
        drops: Drops {
            place: [0.0; 2],
            turn: 0.0,
            sides: [0.0; 2],
            fallen: [0.0; 2],
            pace: 1.0,
            rings: 1,
            radius: 0.35,
            depth: 1.0,
            uneven: 0.0,
            seed: 1,
        },
        speed: 3.5,
        lasts: 2.0,
        pushes: 1.0,
        banks: Banks::Stop,
        is_gone: false,
    }
}

fn dry() -> Ripples {
    let mut own = drop();
    own.drops.depth = 0.0;
    own
}

struct Water {
    size: [usize; 2],
    heights: Vec<f32>,
}

impl Water {
    fn at(&self, [x, y]: [f32; 2]) -> f32 {
        let place = |at: f32, axis: usize| {
            let part = (at / FRAME[axis] + 1.0) / 2.0;
            ((part * self.size[axis] as f32) as usize).min(self.size[axis] - 1)
        };
        self.heights[place(y, 1) * self.size[0] + place(x, 0)]
    }

    /// Как сильно вода качается в прямоугольнике.
    fn stir(&self, across: std::ops::Range<f32>, down: std::ops::Range<f32>) -> f32 {
        const TAPS: usize = 40;
        let along = |range: &std::ops::Range<f32>, tap: usize| {
            range.start + (range.end - range.start) * tap as f32 / TAPS as f32
        };
        let taps = (0..TAPS).flat_map(|y| (0..TAPS).map(move |x| [x, y]));
        let squares = taps.map(|[x, y]| self.at([along(&across, x), along(&down, y)]).powi(2));
        (squares.sum::<f32>() / (TAPS * TAPS) as f32).sqrt()
    }

    /// На каком расстоянии от середины гребень выше всего, если идти в сторону `way`.
    fn crest(&self, way: [f32; 2]) -> f32 {
        let places = (0..500).map(|step| step as f32 * 0.01);
        places
            .max_by(|one, other| {
                let height = |far: f32| self.at(way.map(|side| side * far));
                height(*one).total_cmp(&height(*other))
            })
            .unwrap()
    }
}

impl Scene {
    fn of(things: Vec<Thing>, ripples: Ripples) -> Self {
        Self {
            things,
            ripples,
            detail: 200.0,
            strangers: Vec::new(),
        }
    }

    fn pond(&self) -> Pond {
        let cell = FRAME[1] * 2.0 / self.detail;
        let frame = FRAME.map(|half| (half * 2.0 / cell).round() as u32 / 2 * 2);
        let margin = [frame[1] / 10; 2];
        Pond {
            corner: [0, 1].map(|axis| -FRAME[axis] - margin[axis] as f32 * cell),
            cell,
            size: [0, 1].map(|axis| frame[axis] + margin[axis] * 2),
            shown: [margin, frame],
            clips: vec![self.things.len()],
        }
    }

    fn step(&self, number: usize) -> Step {
        let time = |step: usize| step as f32 / 60.0;
        let mut ripples = self.ripples;
        if ripples.drops.fallen == [0.0; 2] {
            // Одна капля: до второй секунды следующей не будет.
            ripples.drops.fallen = [number, number + 1].map(|step| time(step) * 0.2);
            ripples.drops.pace = 0.2;
        }
        let moments = self.things.iter().map(|thing| {
            let [from, to] = [number, number + 1].map(|step| Hold {
                place: [0, 1].map(|axis| thing.at[axis] + thing.speed[axis] * time(step)),
                turn: 0.0,
            });
            Moment {
                motion: Motion::Held { from, to },
                sizes: [1.0; 2],
                ..Moment::ABSENT
            }
        });
        Step {
            gravity: [0.0, 10.0],
            wind: [0.0; 2],
            drag: 0.0,
            edges: Edges {
                bottom: FRAME[1],
                top: -FRAME[1],
                left: -FRAME[0],
                right: FRAME[0],
            },
            forces: Vec::new(),
            swirl: [0.0; 3],
            is_stirred: number == 0,
            moments: moments.collect(),
            bonds: Vec::new(),
            anchors: Vec::new(),
            stuffs: Vec::new(),
            gases: Vec::new(),
            age: 0.0,
            ripples: vec![ripples],
        }
    }

    fn solver(&self, gpu: &Gpu) -> Solver {
        let outlines = self
            .things
            .iter()
            .map(|thing| Outline::Rectangle { sides: thing.sides });
        let forms: Vec<Form> = outlines.map(|own| Form::new(&own).unwrap()).collect();
        let bodies: Vec<Body> = (0..forms.len())
            .map(|number| Body::solid(number, number, number))
            .collect();
        let setup = Setup {
            forms: &forms,
            bodies: &bodies,
            strangers: &self.strangers,
            pond: Some(self.pond()),
            ..Setup::default()
        };
        Solver::new(&Programs::build(gpu).unwrap(), &setup).unwrap()
    }

    /// Проходит шаги с `from` по `to` и отдаёт, какой стала вода.
    fn go(&self, gpu: &Gpu, solver: &mut Solver, steps: std::ops::Range<usize>) -> Water {
        const TOGETHER: usize = 20;
        let words = self.pond().words();
        let steps: Vec<Step> = steps.map(|number| self.step(number)).collect();
        let mut last = Vec::new();
        for portion in steps.chunks(TOGETHER) {
            let reel = Reel::new(gpu, self.things.len(), portion.len(), 0).unwrap();
            let reel = reel.with_waves(gpu, words).unwrap();
            solver.run(portion, &reel, 0).unwrap().wait(gpu).unwrap();
            let told = download(gpu, reel.waves().unwrap());
            let told: Vec<i16> = bytemuck::allocation::pod_collect_to_vec(&told);
            last = told[(portion.len() - 1) * words * 2..].to_vec();
        }
        Water {
            size: self.pond().shown[1].map(|side| side as usize),
            heights: last
                .iter()
                // Старший бит — берег, знак высоты стоит за ним.
                .map(|half| f32::from(*half << 1 >> 1) / 16383.0 * Pond::HIGHEST)
                .collect(),
        }
    }

    fn after(&self, gpu: &Strict, steps: usize) -> Water {
        self.go(&gpu.0, &mut self.solver(&gpu.0), 0..steps)
    }
}

fn download(gpu: &Gpu, buffer: &gpu::Buffer) -> Vec<u8> {
    let bytes = buffer.size();
    let staging = gpu.create_storage(Purpose::Simulation, bytes).unwrap();
    let mut work = gpu.computation().unwrap();
    let whole = |buffer| Slice { buffer, offset: 0 };
    work.copy(whole(buffer), whole(&staging), bytes).unwrap();
    let told = work.download(whole(&staging), bytes).unwrap();
    let submission = work.submit().unwrap();
    let told = told.read(gpu, submission, Duration::from_secs(20));
    told.unwrap().to_vec()
}

/// Круг круглый и бежит с названной скоростью, какой бы мелкой ни была сетка.
#[test]
fn a_drop_makes_a_round_ring_at_its_own_speed() {
    let gpu = open();
    let crests = |detail: f32, speed: f32, steps: usize| {
        let mut scene = Scene::of(Vec::new(), Ripples { speed, ..drop() });
        scene.detail = detail;
        let water = scene.after(&gpu, steps);
        let slant = std::f32::consts::FRAC_1_SQRT_2;
        [[1.0, 0.0], [0.0, 1.0], [slant, slant]].map(|way| water.crest(way))
    };
    for (detail, speed) in [(140.0, 3.5), (280.0, 3.5), (200.0, 1.75)] {
        let [across, down, slanted] = crests(detail, speed, 70);
        assert!((across - down).abs() < 0.15, "{detail}: {across} {down}");
        assert!(
            (across - slanted).abs() < 0.15,
            "{detail}: {across} {slanted}"
        );
        let [earlier, ..] = crests(detail, speed, 40);
        let measured = (across - earlier) / 0.5;
        assert!(
            (measured / speed - 1.0).abs() < 0.08,
            "{detail}: {measured} вместо {speed}"
        );
    }
}

/// От капли с тремя кругами вода качается ещё долго после первого.
#[test]
fn rings_follow_each_other() {
    let gpu = open();
    let near_middle = |rings: u32| {
        let mut own = drop();
        own.drops.rings = rings;
        Scene::of(Vec::new(), own)
            .after(&gpu, 50)
            .stir(0.3..1.8, -0.5..0.5)
    };
    let (one, three) = (near_middle(1), near_middle(3));
    assert!(three > one * 2.0, "{three} {one}");
}

/// За островом тихо, но волна заходит туда с краёв. Кого вода не замечает, сквозь того проходит.
#[test]
fn an_island_stops_the_wave_and_the_wave_bends_around_it() {
    let gpu = open();
    let island = Thing {
        sides: [0.3, 5.0],
        at: [2.0, 0.0],
        speed: [0.0; 2],
    };
    let behind = |banks: Banks, strangers: Vec<(usize, usize)>, steps: usize| {
        let mut scene = Scene::of(vec![island], Ripples { banks, ..drop() });
        scene.strangers = strangers;
        scene.after(&gpu, steps).stir(2.4..3.6, -1.0..1.0)
    };
    let open_water = behind(Banks::Pass, Vec::new(), 55);
    let hidden = behind(Banks::Stop, Vec::new(), 55);
    assert!(open_water > 0.01, "{open_water}");
    assert!(hidden < open_water / 20.0, "{hidden} против {open_water}");
    let stranger = behind(Banks::Stop, vec![(0, 1)], 55);
    assert!((stranger - open_water).abs() < open_water / 20.0);
    // Позже волна обходит остров и встречается за ним.
    let later = behind(Banks::Stop, Vec::new(), 100);
    assert!(later > hidden * 5.0 + 0.001, "{later} после {hidden}");
}

/// Тело, которое едет, гонит волну перед собой, а стоящее воду не трогает.
#[test]
fn a_moving_body_makes_waves_and_a_still_one_does_not() {
    let gpu = open();
    let stir = |speed: f32, pushes: f32| {
        let boat = Thing {
            sides: [1.0, 1.0],
            at: [-3.0, 0.0],
            speed: [speed, 0.0],
        };
        let water = Scene::of(vec![boat], Ripples { pushes, ..dry() }).after(&gpu, 60);
        water.stir(-4.0..4.0, -3.0..3.0)
    };
    assert_eq!(stir(0.0, 1.0), 0.0);
    assert_eq!(stir(3.0, 0.0), 0.0);
    let (slow, strong) = (stir(3.0, 1.0), stir(3.0, 2.0));
    assert!(slow > 0.01, "{slow}");
    assert!((strong / slow - 2.0).abs() < 0.2, "{slow} {strong}");
}

/// От края кадра волна отражается, если просили, а иначе уходит за него и не возвращается.
#[test]
fn waves_leave_the_frame_unless_its_edges_hold_them() {
    let gpu = open();
    let left = |edges: [bool; 4]| {
        let own = Ripples {
            edges,
            lasts: 100.0,
            ..drop()
        };
        Scene::of(Vec::new(), own)
            .after(&gpu, 150)
            .stir(-3.0..3.0, -3.0..3.0)
    };
    let (open_, closed) = (left([false; 4]), left([true; 4]));
    assert!(closed > open_ * 4.0, "{closed} {open_}");
}

/// Дождь после снимка идёт ровно так же, как без остановки.
#[test]
fn rain_goes_on_from_a_snapshot() {
    let gpu = open();
    let boat = Thing {
        sides: [1.0, 1.0],
        at: [-3.0, 0.0],
        speed: [2.0, 0.0],
    };
    let rain = |number: usize| {
        let mut own = drop();
        own.drops.sides = FRAME.map(|half| half * 2.0);
        own.drops.uneven = 1.0;
        own.drops.fallen = [number, number + 1].map(|step| step as f32 * 0.4);
        own.drops.pace = 24.0;
        own.drops.rings = 3;
        Scene::of(vec![boat], own)
    };
    let go = |solver: &mut Solver, steps: std::ops::Range<usize>| {
        let water = steps.map(|step| rain(step).go(&gpu.0, solver, step..step + 1));
        water.last().unwrap().heights
    };
    let mut solver = rain(0).solver(&gpu.0);
    let whole = go(&mut solver, 0..60);
    let mut solver = rain(0).solver(&gpu.0);
    go(&mut solver, 0..30);
    let kept = solver.keep().unwrap();
    go(&mut solver, 30..40);
    solver.rewind(Some(kept));
    assert_eq!(go(&mut solver, 30..60), whole);
    assert!(whole.iter().any(|height| height.abs() > 0.02));
}

/// Без ленты и без записей расчёт отказывается, а не рисует мусор.
#[test]
fn a_world_with_waves_wants_a_tape_and_records() {
    let gpu = open();
    let scene = Scene::of(Vec::new(), drop());
    let mut solver = scene.solver(&gpu.0);
    let bare = Reel::new(&gpu.0, 1, 1, 0).unwrap();
    assert!(solver.run(&[scene.step(0)], &bare, 0).is_err());
    let reel = Reel::new(&gpu.0, 1, 1, 0).unwrap();
    let reel = reel.with_waves(&gpu.0, scene.pond().words()).unwrap();
    let mut empty = scene.step(0);
    empty.ripples.clear();
    assert!(solver.run(&[empty], &reel, 0).is_err());
}

/// Картинки: `WAVE_FRAMES=папка cargo test --release -p physics --test ripples frames -- --ignored`
#[test]
#[ignore = "рисует картинки, а не проверяет"]
fn frames() {
    let gpu = open();
    let folder = std::path::PathBuf::from(std::env::var("WAVE_FRAMES").unwrap());
    let thing = |sides, at, speed| Thing { sides, at, speed };
    let scenes = [
        ("drop", {
            let mut own = drop();
            own.drops.rings = 3;
            Scene::of(Vec::new(), own)
        }),
        (
            "island",
            Scene::of(vec![thing([1.0, 3.0], [2.5, 0.0], [0.0; 2])], drop()),
        ),
        (
            "boat",
            Scene::of(vec![thing([0.8, 0.8], [-7.0, 0.0], [5.0, 1.0])], dry()),
        ),
    ];
    for (name, scene) in scenes {
        for steps in [30, 60, 120] {
            let water = scene.after(&gpu, steps);
            let shade = |height: &f32| (128.0 + height * 400.0).clamp(0.0, 255.0) as u8;
            let mut file = format!("P5 {} {} 255\n", water.size[0], water.size[1]).into_bytes();
            file.extend(water.heights.iter().map(shade));
            std::fs::write(folder.join(format!("{name}-{steps}.pgm")), file).unwrap();
        }
    }
}

/// Сколько стоит шаг: `cargo test --release -p physics --test ripples cost -- --ignored --nocapture`
#[test]
#[ignore = "меряет время, а не проверяет"]
fn cost() {
    let gpu = open();
    for detail in [180.0, 270.0, 540.0] {
        let mut scene = Scene::of(Vec::new(), drop());
        scene.detail = detail;
        let mut solver = scene.solver(&gpu.0);
        scene.go(&gpu.0, &mut solver, 0..20);
        let start = std::time::Instant::now();
        scene.go(&gpu.0, &mut solver, 20..120);
        println!("{detail}: {:?} на шаг", start.elapsed() / 100);
    }
}
