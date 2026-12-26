//! Дым и огонь на настоящем Vulkan со строгой проверкой: поднимаются, обтекают тела, не проходят сквозь стенки и повторяются.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use gpu::{Gpu, Purpose, Slice, Validation};
use physics::*;
use std::{f32::consts::FRAC_PI_2, time::Duration};

const GRAVITY: f32 = 10.0;
/// Скорость звука в воде: насколько она сжимается.
const SOUND: f32 = 40.0;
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

/// Тело, которое ведёт анимация: форма, место и скорость.
struct Thing {
    outline: Outline,
    at: [f32; 2],
    speed: [f32; 2],
}

struct Scene {
    things: Vec<Thing>,
    gases: Vec<Gas>,
    /// Клеток крупной сетки в высоте кадра.
    detail: f32,
    wind: [f32; 2],
    /// Сколько шагов источник открыт.
    opens: usize,
    strangers: Vec<(usize, usize)>,
    /// Кусок воды, который падает с самого начала: стороны и середина.
    water: Option<[[f32; 2]; 2]>,
}

fn smoke() -> Gas {
    let up = Hold {
        place: [0.0, 4.0],
        turn: -FRAC_PI_2,
    };
    Gas {
        edges: [false; 4],
        source: GasSource::Spout {
            width: 0.9,
            speed: 2.5,
        },
        stands: [up; 2],
        sizes: [1.0; 2],
        carrier: None,
        soot: 1.0,
        heat: 1.0,
        rise: 7.0,
        sink: 0.0,
        swirl: 1.0,
        lasts: 4.0,
        cools: 0.6,
        fumes: 0.0,
        swells: 0.0,
        windage: 1.0,
        burns: false,
        relights: None,
        seed: 1,
        is_gone: false,
    }
}

fn fire() -> Gas {
    Gas {
        source: GasSource::Spout {
            width: 1.6,
            speed: 1.5,
        },
        soot: 0.0,
        heat: 1.0,
        rise: 26.0,
        cools: 5.0,
        fumes: 0.5,
        swells: 1.5,
        lasts: 1.5,
        burns: true,
        ..smoke()
    }
}

fn wall(sides: [f32; 2], at: [f32; 2]) -> Thing {
    Thing {
        outline: Outline::Rectangle { sides },
        at,
        speed: [0.0; 2],
    }
}

/// Копоть и жар в каждой клетке ленты.
struct Picture {
    size: [usize; 2],
    cells: Vec<[f32; 2]>,
}

impl Picture {
    /// Среднее в прямоугольнике, заданном в единицах расчёта.
    fn mean(&self, across: std::ops::Range<f32>, down: std::ops::Range<f32>) -> f32 {
        let place = |at: f32, axis: usize| {
            let part = (at / FRAME[axis] + 1.0) / 2.0;
            ((part * self.size[axis] as f32) as usize).min(self.size[axis])
        };
        let (left, right) = (place(across.start, 0), place(across.end, 0));
        let (top, bottom) = (place(down.start, 1), place(down.end, 1));
        let rows = (top..bottom).flat_map(|y| (left..right).map(move |x| y * self.size[0] + x));
        let (mut sum, mut count) = (0.0, 0);
        for slot in rows {
            sum += self.cells[slot][0] + self.cells[slot][1];
            count += 1;
        }
        sum / count as f32
    }
}

impl Scene {
    fn of(things: Vec<Thing>, gases: Vec<Gas>) -> Self {
        Self {
            things,
            gases,
            detail: 96.0,
            wind: [0.0; 2],
            opens: usize::MAX,
            strangers: Vec::new(),
            water: None,
        }
    }

    /// Сетка воды и сколько крупинок в ряду.
    fn basin(&self) -> Option<(Basin, u32)> {
        const CELL: f32 = 0.12;
        let [sides, _] = self.water?;
        let [row, rows] = sides.map(|side| (side / (CELL * 0.5)) as u32);
        let basin = Basin {
            corner: FRAME.map(|half| -half - 1.0),
            cell: CELL,
            size: FRAME.map(|half| ((half + 1.0) * 2.0 / CELL).ceil() as u32 + 2),
            shares: Basin::shares_for(CELL, SOUND),
            grains: (row * rows) as usize,
            clips: vec![self.things.len() + self.gases.len()],
        };
        Some((basin, row))
    }

    /// Вся вода появляется на первом шаге.
    fn stuffs(&self, number: usize) -> Vec<Stuff> {
        let Some(((basin, row), [sides, place])) = self.basin().zip(self.water) else {
            return Vec::new();
        };
        let whole = basin.grains;
        vec![Stuff {
            build: Build::Liquid,
            edges: [true, false, false, false],
            weight: 2.0,
            sound: SOUND,
            thickness: 0.0,
            grip: 0.0,
            lively: 0.9,
            windage: 1.0,
            sticky: 0.0,
            grains: if number == 0 { 0..whole } else { whole..whole },
            source: Source::Box {
                sides,
                laid: Laid::Rows(row),
            },
            stands: [Hold { place, turn: 0.0 }; 2],
            sizes: [1.0; 2],
            seed: 1,
            vessel: None,
            is_gone: false,
        }]
    }

    fn air(&self) -> Air {
        let cell = FRAME[1] * 2.0 / self.detail;
        let frame = FRAME.map(|half| (half * 2.0 / cell).round() as u32);
        let size = frame.map(|side| (side + side / 5).next_multiple_of(Air::TOGETHER));
        let margin = [0, 1].map(|axis| (size[axis] - frame[axis]) / 2);
        let corner = [0, 1].map(|axis| -FRAME[axis] - margin[axis] as f32 * cell);
        let bodies = self.things.len();
        Air {
            corner,
            cell,
            size,
            shown: [margin, frame].map(|side| side.map(|side| side * Air::FINER)),
            clips: (0..self.gases.len()).map(|own| bodies + own).collect(),
        }
    }

    fn step(&self, number: usize) -> Step {
        let time = |step: usize| step as f32 / 60.0;
        let gases = self.gases.iter().map(|gas| {
            let mut gas = gas.clone();
            if number >= self.opens {
                (gas.soot, gas.heat) = (0.0, 0.0);
            }
            gas
        });
        let moments = self.things.iter().map(|thing| {
            let [from, to] = [number, number + 1].map(|step| Hold {
                place: [0, 1].map(|axis| thing.at[axis] + thing.speed[axis] * time(step)),
                turn: 0.0,
            });
            Moment {
                motion: Motion::Held { from, to },
                edges: [true; 4],
                sizes: [1.0; 2],
                turns: Turns::Freely,
                friction: 0.6,
                bounce: 0.0,
                weight: 1.0,
                windage: 1.0,
                thickness: 0.0,
                frame: [Hold::default(); 2],
                living: None,
                fragile: None,
            }
        });
        Step {
            gravity: [0.0, GRAVITY],
            wind: self.wind,
            drag: 0.3 * self.wind[0].abs(),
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
            stuffs: self.stuffs(number),
            gases: gases.collect(),
            age: number as f32,
            ripples: Vec::new(),
        }
    }

    fn solver(&self, gpu: &Gpu) -> Solver {
        let forms = self.things.iter().map(|thing| Form::new(&thing.outline));
        let forms: Vec<Form> = forms.collect::<Option<_>>().unwrap();
        let bodies = (0..forms.len()).map(|number| Body::solid(number, number, number));
        let bodies: Vec<Body> = bodies.collect();
        let setup = Setup {
            forms: &forms,
            bodies: &bodies,
            strangers: &self.strangers,
            air: Some(self.air()),
            basin: self.basin().map(|(basin, _)| basin),
            ..Setup::default()
        };
        Solver::new(&Programs::build(gpu).unwrap(), &setup).unwrap()
    }

    /// Проходит шаги с `from` по `to` и отдаёт последнюю картинку каждого слоя.
    fn go(&self, gpu: &Gpu, solver: &mut Solver, steps: std::ops::Range<usize>) -> Vec<Picture> {
        const TOGETHER: usize = 20;
        let mut last = Vec::new();
        let steps: Vec<Step> = steps.map(|number| self.step(number)).collect();
        let words = self.air().words();
        for portion in steps.chunks(TOGETHER) {
            let reel = Reel::new(gpu, self.things.len(), portion.len(), 0).unwrap();
            let reel = reel.with_gas(gpu, words).unwrap();
            let grains = self.basin().map_or(0, |(basin, _)| basin.grains);
            let reel = reel.with_grains(gpu, grains).unwrap();
            solver.run(portion, &reel, 0).unwrap().wait(gpu).unwrap();
            let told = download(gpu, reel.gas().unwrap());
            let told: Vec<u32> = bytemuck::allocation::pod_collect_to_vec(&told);
            last = told[(portion.len() - 1) * words..].to_vec();
        }
        let size = self.air().shown[1].map(|side| side as usize);
        let layers = last.chunks(words / self.gases.len()).zip(&self.gases);
        let layers = layers.map(|(words, gas)| {
            let halves = words.iter().flat_map(|word| [word & 0xffff, word >> 16]);
            let cells = halves.map(|half| {
                let root = |part: u32, most: f32| (part as f32 / most).powi(2);
                if gas.burns {
                    [root(half & 0xff, 255.0) * 4.0, root(half >> 8, 255.0)]
                } else {
                    [root(half, 65535.0) * 4.0, 0.0]
                }
            });
            Picture {
                size,
                cells: cells.collect(),
            }
        });
        layers.collect()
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

/// Тёплый дым поднимается, а холодный и тяжёлый стелется вниз.
#[test]
fn warm_smoke_rises_and_heavy_smoke_sinks() {
    let gpu = open();
    let still = Gas {
        source: GasSource::Box { sides: [2.0, 1.0] },
        stands: [Hold::default(); 2],
        swirl: 0.0,
        ..smoke()
    };
    let heavy = Gas {
        heat: 0.0,
        sink: 6.0,
        ..still.clone()
    };
    let halves = |gas: Gas| {
        let scene = Scene {
            opens: 1,
            ..Scene::of(Vec::new(), vec![gas])
        };
        let shown = scene.go(&gpu.0, &mut scene.solver(&gpu.0), 0..90);
        [-4.0..-1.0, 1.0..4.0].map(|down| shown[0].mean(-4.0..4.0, down))
    };
    let [above, below] = halves(still);
    assert!(above > below * 5.0, "тёплый: сверху {above}, снизу {below}");
    let [above, below] = halves(heavy);
    assert!(
        below > above * 5.0,
        "тяжёлый: сверху {above}, снизу {below}"
    );
}

/// Полка вчетверо тоньше клетки дым не пропускает, а того, с кем он не встречается, не замечает.
#[test]
fn a_thin_shelf_stops_smoke_unless_they_are_strangers() {
    let gpu = open();
    let above = |strangers: Vec<(usize, usize)>| {
        let shelf = wall([24.0, 0.028], [0.0, 1.0]);
        let scene = Scene {
            strangers,
            ..Scene::of(vec![shelf], vec![smoke()])
        };
        let shown = scene.go(&gpu.0, &mut scene.solver(&gpu.0), 0..240);
        let below = shown[0].mean(-3.0..3.0, 1.2..4.0);
        assert!(below > 0.01, "под полкой дыма нет: {below}");
        shown[0].mean(-9.0..9.0, -5.0..0.9)
    };
    assert_eq!(above(Vec::new()), 0.0);
    let through = above(vec![(0, 1)]);
    assert!(through > 0.001, "сквозь чужую полку прошло {through}");
}

/// Рука, которая едет сквозь дым, уносит его за собой, а ветер — весь.
#[test]
fn a_moving_body_and_wind_carry_smoke_away() {
    let gpu = open();
    let cloud = Gas {
        source: GasSource::Box { sides: [3.0, 4.0] },
        stands: [Hold::default(); 2],
        rise: 0.0,
        swirl: 0.0,
        lasts: 100.0,
        ..smoke()
    };
    let sides = |things: Vec<Thing>, wind: [f32; 2]| {
        let scene = Scene {
            opens: 1,
            wind,
            ..Scene::of(things, vec![cloud.clone()])
        };
        let shown = scene.go(&gpu.0, &mut scene.solver(&gpu.0), 0..100);
        [-8.0..-1.6, 1.6..8.0].map(|across| shown[0].mean(across, -5.0..5.0))
    };
    let [left, right] = sides(Vec::new(), [0.0; 2]);
    assert!((left - right).abs() < 0.005, "{left} {right}");
    let hand = Thing {
        speed: [6.0, 0.0],
        ..wall([0.6, 2.0], [-5.0, 0.0])
    };
    let [left, right] = sides(vec![hand], [0.0; 2]);
    assert!(right > left + 0.02, "рука: {left} {right}");
    let [left, right] = sides(Vec::new(), [5.0, 0.0]);
    assert!(right > left + 0.05, "ветер: {left} {right}");
}

/// Те же шаги дают тот же дым до последнего знака, и со снимка на середине — тоже.
#[test]
fn the_same_steps_give_the_same_smoke() {
    let gpu = open();
    let things = || {
        vec![Thing {
            speed: [2.0, 0.0],
            ..wall([1.0, 1.0], [-3.0, 0.5])
        }]
    };
    let scene = Scene::of(things(), vec![smoke(), fire()]);
    let mut solver = scene.solver(&gpu.0);
    scene.go(&gpu.0, &mut solver, 0..45);
    let half_way = solver.keep().unwrap();
    let whole = scene.go(&gpu.0, &mut solver, 45..120);
    solver.rewind(Some(half_way));
    let again = scene.go(&gpu.0, &mut solver, 45..120);
    solver.rewind(None);
    let anew = scene.go(&gpu.0, &mut solver, 0..120);
    for layer in 0..2 {
        assert!(whole[layer].mean(-9.0..9.0, -5.0..5.0) > 0.001);
        assert!(whole[layer].cells == again[layer].cells, "со снимка");
        assert!(whole[layer].cells == anew[layer].cells, "с начала");
    }
}

/// Пламя остывает и превращается в дым, закрытый источник больше не дымит, а кончившийся клип пуст.
#[test]
fn a_flame_burns_out_into_smoke_and_ends_with_its_clip() {
    let gpu = open();
    let scene = Scene {
        opens: 60,
        ..Scene::of(
            Vec::new(),
            vec![Gas {
                lasts: 20.0,
                ..fire()
            }],
        )
    };
    let mut solver = scene.solver(&gpu.0);
    let total = |shown: &[Picture], part: usize| {
        let cells = shown[0].cells.iter();
        cells.map(|cell| cell[part]).sum::<f32>() / shown[0].cells.len() as f32
    };
    let burning = scene.go(&gpu.0, &mut solver, 0..60);
    let burnt = scene.go(&gpu.0, &mut solver, 60..260);
    let flame = total(&burning, 1);
    assert!(flame > 0.001, "пламени нет: {flame}");
    assert!(total(&burnt, 1) < flame * 0.05);
    assert!(total(&burnt, 0) > total(&burning, 0) * 0.5);
    let mut ended = scene;
    ended.gases[0].is_gone = true;
    let ended = ended.go(&gpu.0, &mut solver, 260..261);
    assert!(ended[0].cells.iter().all(|cell| *cell == [0.0; 2]));
}

/// Подробность меняет мелочи, а не то, куда дым поднялся.
#[test]
fn detail_does_not_change_how_high_it_goes() {
    let gpu = open();
    let height = |detail: f32| {
        let scene = Scene {
            detail,
            ..Scene::of(Vec::new(), vec![smoke()])
        };
        let shown = scene.go(&gpu.0, &mut scene.solver(&gpu.0), 0..150);
        let row = (0..108).find(|row| {
            let top = -5.4 + *row as f32 * 0.1;
            shown[0].mean(-9.0..9.0, top..top + 0.1) > 0.004
        });
        5.4 - row.unwrap() as f32 * 0.1
    };
    let [coarse, fine] = [64.0, 128.0].map(height);
    assert!((coarse - fine).abs() < 1.3, "{coarse} и {fine}");
}

/// Мир и шаг, которые друг другу не подходят, расчёт не начинает.
/// Вода сбивает пламя, источник какое-то время мокрый, а потом загорается снова. Кого вода не касается, тот горит как горел.
#[test]
fn water_puts_out_fire_until_the_place_dries() {
    let gpu = open();
    let burnt = |relights: Option<f32>, moments: [usize; 3]| {
        let mut scene = Scene::of(Vec::new(), vec![Gas { relights, ..fire() }]);
        scene.water = Some([[4.0, 2.0], [0.0, -4.0]]);
        let mut solver = scene.solver(&gpu.0);
        let mut from = 0;
        moments.map(|to| {
            let heat = scene.go(&gpu.0, &mut solver, from..to);
            from = to;
            heat[0].cells.iter().map(|own| own[1]).sum::<f32>()
        })
    };
    // Вода долетает до пола примерно за секунду, брызги падают ещё две, а потом место сохнет.
    let [before, doused, again] = burnt(Some(0.3), [50, 100, 330]);
    assert!(before > 100.0, "{before}");
    assert!(doused < before * 0.05, "{doused} из {before}");
    assert!(again > before * 0.5, "{again} из {before}");
    let [before, untouched, _] = burnt(None, [50, 100, 101]);
    assert!(untouched > before * 0.5, "{untouched} из {before}");
}

/// Мокрое место помнит и снимок: пересчёт с середины даёт ту же картинку.
#[test]
fn a_snapshot_remembers_what_is_wet() {
    let gpu = open();
    let relights = Some(1.5);
    let mut scene = Scene::of(Vec::new(), vec![Gas { relights, ..fire() }]);
    scene.water = Some([[4.0, 2.0], [0.0, -4.0]]);
    let mut solver = scene.solver(&gpu.0);
    scene.go(&gpu.0, &mut solver, 0..100);
    let kept = solver.keep().unwrap();
    let first = scene.go(&gpu.0, &mut solver, 100..200);
    solver.rewind(Some(kept));
    let second = scene.go(&gpu.0, &mut solver, 100..200);
    assert!(first[0].cells == second[0].cells);
}

#[test]
fn wrong_worlds_are_refused() {
    let gpu = open();
    let scene = Scene::of(Vec::new(), vec![smoke()]);
    let mut solver = scene.solver(&gpu.0);
    let bare = Reel::new(&gpu.0, 0, 1, 0).unwrap();
    assert!(
        solver.run(&[scene.step(0)], &bare, 0).is_err(),
        "лента без дыма"
    );
    let reel = bare.with_gas(&gpu.0, scene.air().words()).unwrap();
    let mut empty = scene.step(0);
    empty.gases.clear();
    assert!(solver.run(&[empty], &reel, 0).is_err(), "шаг без дыма");
    let mut formless = scene.step(0);
    formless.gases[0].source = GasSource::Form { form: 7 };
    assert!(
        solver.run(&[formless], &reel, 0).is_err(),
        "нет такой формы"
    );
    let uneven = Air {
        size: [100, 64],
        ..scene.air()
    };
    let setup = Setup {
        air: Some(uneven),
        ..Setup::default()
    };
    assert!(Solver::new(&Programs::build(&gpu.0).unwrap(), &setup).is_err());
}

/// Картинки для глаза: `GAS_FRAMES=<папка> cargo test -p physics --test gas gas_frames -- --ignored`.
#[test]
#[ignore = "пишет картинки, смотрит на них человек"]
fn gas_frames() {
    let folder = std::env::var("GAS_FRAMES").expect("куда складывать картинки");
    let detail = std::env::var("GAS_DETAIL").map_or(180.0, |own| own.parse().unwrap());
    let gpu = open();
    let ball = |at: [f32; 2], speed: [f32; 2]| Thing {
        outline: Outline::Disc { radius: 1.0 },
        at,
        speed,
    };
    let scenes = [
        ("plume", Scene::of(Vec::new(), vec![smoke()])),
        (
            "ball",
            Scene::of(vec![ball([0.0, 0.5], [0.0; 2])], vec![smoke()]),
        ),
        (
            "hand",
            Scene::of(vec![ball([-9.0, 0.0], [4.0, 0.0])], vec![smoke()]),
        ),
        ("fire", Scene::of(Vec::new(), vec![fire()])),
        (
            "wild",
            Scene::of(
                Vec::new(),
                vec![Gas {
                    swirl: 2.5,
                    ..smoke()
                }],
            ),
        ),
        (
            "wide",
            Scene::of(
                Vec::new(),
                vec![Gas {
                    source: GasSource::Box { sides: [7.0, 0.5] },
                    stands: [Hold {
                        place: [0.0, 4.6],
                        turn: 0.0,
                    }; 2],
                    ..fire()
                }],
            ),
        ),
        (
            "firewall",
            Scene::of(vec![wall([5.0, 0.1], [1.0, 0.0])], vec![fire()]),
        ),
    ];
    for (name, scene) in scenes {
        let scene = Scene { detail, ..scene };
        let mut solver = scene.solver(&gpu.0);
        let mut from = 0;
        for until in [60, 120, 240, 400] {
            let pictures = scene.go(&gpu.0, &mut solver, from..until);
            from = until;
            save(&format!("{folder}/{name}-{until}.ppm"), &pictures[0]);
        }
    }
}

/// Сколько стоит шаг: `cargo test --release -p physics --test gas gas_cost -- --ignored --nocapture`.
#[test]
#[ignore = "замер"]
#[allow(clippy::print_stdout)]
fn gas_cost() {
    let gpu = open();
    for detail in [96.0, 135.0, 180.0, 270.0] {
        for gases in [vec![smoke()], vec![fire(), smoke()]] {
            let layers = gases.len();
            let things = vec![wall([5.0, 0.1], [1.0, 0.0])];
            let scene = Scene {
                detail,
                ..Scene::of(things, gases)
            };
            let mut solver = scene.solver(&gpu.0);
            scene.go(&gpu.0, &mut solver, 0..60);
            let start = std::time::Instant::now();
            scene.go(&gpu.0, &mut solver, 60..180);
            let spent = start.elapsed().as_secs_f64() * 1000.0 / 120.0;
            let Air { size, .. } = scene.air();
            println!("{detail}: сетка {size:?}, слоёв {layers}: {spent:.2} мс на шаг");
        }
    }
}

fn save(path: &str, picture: &Picture) {
    let mut bytes = format!("P6 {} {} 255\n", picture.size[0], picture.size[1]).into_bytes();
    for [soot, heat] in &picture.cells {
        let veil = 1.0 - (-soot * 1.6).exp();
        let glow = [heat * 3.0, heat * heat * 2.2, heat.powi(4)];
        for channel in glow {
            bytes.push(((veil * 0.7 + channel).min(1.0) * 255.0) as u8);
        }
    }
    std::fs::write(path, bytes).unwrap();
}
