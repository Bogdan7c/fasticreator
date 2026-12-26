//! Вещество на настоящем Vulkan со строгой проверкой: вода, песок, снег и мёд ведут себя как положено и толкаются с телами.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use gpu::{Gpu, Purpose, Slice, Validation};
use physics::*;
use std::{f32::consts::FRAC_PI_2, time::Duration};

const GRAVITY: f32 = 10.0;
const CELL: f32 = 10.8 / 96.0;
const SOUND: f32 = 40.0;
/// Половины кадра в единицах расчёта.
const FRAME: [f32; 2] = [9.6, 5.4];
/// Насколько сетка шире кадра с каждой стороны.
const MARGIN: f32 = 2.7;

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

/// Тело: форма, место, вес, держит ли его анимация.
struct Thing {
    outline: Outline,
    at: [f32; 2],
    weight: f32,
    is_held: bool,
}

struct Scene {
    things: Vec<Thing>,
    /// Вещество и сколько его выливается за шаг; прямоугольник и форма появляются сразу.
    stuffs: Vec<(Stuff, Amount)>,
    strangers: Vec<(usize, usize)>,
    cell: f32,
    /// На какую долю клетки сдвинута сетка.
    shift: f32,
    wind: [f32; 2],
}

#[derive(Clone, Copy)]
enum Amount {
    AtOnce,
    /// Сколько крупинок за шаг и сколько шагов.
    PerStep(usize, usize),
}

struct Played {
    /// Места крупинок каждого вещества после каждого запомненного шага.
    grains: Vec<Vec<Option<[f32; 2]>>>,
    states: Vec<Vec<State>>,
    news: Vec<News>,
}

fn water() -> Stuff {
    Stuff {
        build: Build::Liquid,
        edges: [true; 4],
        weight: 2.0,
        sound: SOUND,
        thickness: 0.0,
        grip: 0.0,
        lively: 0.9,
        windage: 1.0,
        sticky: 0.0,
        grains: 0..0,
        source: Source::Spout {
            width: 0.6,
            speed: 6.0,
        },
        stands: [Hold::default(); 2],
        sizes: [1.0; 2],
        seed: 1,
        vessel: None,
        is_gone: false,
    }
}

fn honey() -> Stuff {
    Stuff {
        thickness: 6.0,
        sticky: 0.9,
        ..water()
    }
}

fn sand() -> Stuff {
    Stuff {
        build: Build::Sand {
            shear: 0.5,
            slope: 0.6,
        },
        grip: 0.8,
        lively: 0.2,
        ..water()
    }
}

fn snow() -> Stuff {
    Stuff {
        build: Build::Snow {
            shear: 0.45,
            crush: 0.03,
            split: 0.015,
            harden: 10.0,
        },
        weight: 0.8,
        grip: 0.6,
        ..water()
    }
}

fn jelly() -> Stuff {
    Stuff {
        build: Build::Springy { shear: 0.2 },
        ..water()
    }
}

fn clay() -> Stuff {
    Stuff {
        build: Build::Plastic {
            shear: 0.3,
            hold: 0.04,
        },
        grip: 0.7,
        lively: 0.2,
        ..water()
    }
}

/// Прямоугольник вещества и сколько в нём крупинок.
fn block(stuff: Stuff, cell: f32, sides: [f32; 2], place: [f32; 2]) -> Stuff {
    let row = (sides[0] / (cell * 0.5)) as u32;
    let rows = (sides[1] / (cell * 0.5)) as u32;
    Stuff {
        source: Source::Box {
            sides,
            laid: Laid::Rows(row),
        },
        stands: [Hold { place, turn: 0.0 }; 2],
        grains: 0..(row * rows) as usize,
        ..stuff
    }
}

fn wall(sides: [f32; 2], at: [f32; 2]) -> Thing {
    Thing {
        outline: Outline::Rectangle { sides },
        at,
        weight: 1.0,
        is_held: true,
    }
}

impl Scene {
    fn of(things: Vec<Thing>, stuffs: Vec<(Stuff, Amount)>) -> Self {
        Self {
            things,
            stuffs,
            strangers: Vec::new(),
            cell: CELL,
            shift: 0.0,
            wind: [0.0; 2],
        }
    }

    fn basin(&self) -> Basin {
        let corner = FRAME.map(|half| -half - MARGIN - self.shift * self.cell);
        let count = |half: f32| ((half + MARGIN) * 2.0 / self.cell).ceil() as u32 + 2;
        let grains = self.stuffs.iter().map(|(stuff, amount)| match amount {
            Amount::AtOnce => stuff.grains.len(),
            Amount::PerStep(count, steps) => count * steps,
        });
        let bodies = self.things.len();
        Basin {
            corner,
            cell: self.cell,
            size: FRAME.map(count),
            shares: Basin::shares_for(self.cell, SOUND),
            grains: grains.sum(),
            clips: (0..self.stuffs.len()).map(|own| bodies + own).collect(),
        }
    }

    /// Какие крупинки у вещества `number` свои.
    fn range(&self, number: usize) -> std::ops::Range<usize> {
        let mut first = 0;
        for (place, (stuff, amount)) in self.stuffs.iter().enumerate() {
            let count = match amount {
                Amount::AtOnce => stuff.grains.len(),
                Amount::PerStep(count, steps) => count * steps,
            };
            if place == number {
                return first..first + count;
            }
            first += count;
        }
        panic!("нет такого вещества");
    }

    fn step(&self, number: usize) -> Step {
        let stuffs = self
            .stuffs
            .iter()
            .enumerate()
            .map(|(place, (stuff, amount))| {
                let own = self.range(place);
                let grains = match *amount {
                    Amount::AtOnce if number == 0 => own,
                    Amount::AtOnce => own.end..own.end,
                    Amount::PerStep(count, steps) => {
                        let at = |step: usize| own.start + count * step.min(steps);
                        at(number)..at(number + 1)
                    }
                };
                Stuff {
                    grains,
                    ..stuff.clone()
                }
            });
        Step {
            gravity: [0.0, GRAVITY],
            wind: self.wind,
            drag: 0.03 + 0.06 * self.wind[0].abs(),
            edges: Edges {
                bottom: FRAME[1],
                top: -FRAME[1],
                left: -FRAME[0],
                right: FRAME[0],
            },
            forces: Vec::new(),
            swirl: [0.0; 3],
            is_stirred: number == 0,
            moments: self
                .things
                .iter()
                .map(|thing| {
                    let hold = Hold {
                        place: thing.at,
                        turn: 0.0,
                    };
                    Moment {
                        motion: match (thing.is_held, number) {
                            (true, _) => Motion::Held {
                                from: hold,
                                to: hold,
                            },
                            (false, 0) => Motion::Released {
                                from: hold,
                                how: Release::AtRest,
                                launch: [0.0; 3],
                            },
                            (false, _) => Motion::Free,
                        },
                        edges: [true; 4],
                        sizes: [1.0; 2],
                        turns: Turns::Freely,
                        friction: 0.6,
                        bounce: 0.0,
                        weight: thing.weight,
                        windage: 1.0,
                        thickness: 0.0,
                        frame: [Hold::default(); 2],
                        living: None,
                        fragile: None,
                    }
                })
                .collect(),
            bonds: Vec::new(),
            anchors: Vec::new(),
            stuffs: stuffs.collect(),
            gases: Vec::new(),
            age: 0.0,
            ripples: Vec::new(),
        }
    }

    fn solver(&self, gpu: &Gpu) -> Solver {
        let forms: Vec<Form> = self
            .things
            .iter()
            .map(|thing| Form::new(&thing.outline).unwrap())
            .collect();
        let bodies: Vec<Body> = (0..forms.len())
            .map(|number| Body::solid(number, number, number))
            .collect();
        let setup = Setup {
            forms: &forms,
            bodies: &bodies,
            strangers: &self.strangers,
            basin: Some(self.basin()),
            ..Setup::default()
        };
        Solver::new(&Programs::build(gpu).unwrap(), &setup).unwrap()
    }

    /// Проходит шаги и запоминает каждый `every`-й.
    fn play(&self, gpu: &Gpu, seconds: f32, every: usize) -> Played {
        let mut solver = self.solver(gpu);
        let count = (seconds * 60.0) as usize;
        let steps: Vec<Step> = (0..count).map(|number| self.step(number)).collect();
        let mut played = Played {
            grains: Vec::new(),
            states: Vec::new(),
            news: Vec::new(),
        };
        for portion in steps.chunks(every) {
            let reel = self.reel(gpu, portion.len());
            let news = solver.run(portion, &reel, 0).unwrap().wait(gpu).unwrap();
            played.news.extend(news);
            let last = self.places(gpu, &reel, portion.len()).pop().unwrap();
            played.grains.push(last);
            let snapshot = solver.keep().unwrap();
            let bytes = snapshot.states().size();
            let states = download(gpu, snapshot.states(), bytes);
            played
                .states
                .push(bytemuck::allocation::pod_collect_to_vec(&states));
        }
        played
    }

    fn reel(&self, gpu: &Gpu, steps: usize) -> Reel {
        let reel = Reel::new(gpu, self.things.len(), steps, 0).unwrap();
        reel.with_grains(gpu, self.basin().grains).unwrap()
    }

    /// Где крупинки после каждого шага ленты, в единицах расчёта.
    fn places(&self, gpu: &Gpu, reel: &Reel, steps: usize) -> Vec<Vec<Option<[f32; 2]>>> {
        let basin = self.basin();
        let told = download(
            gpu,
            reel.grains().unwrap(),
            (basin.grains * steps * 4) as u64,
        );
        let told: Vec<u32> = bytemuck::allocation::pod_collect_to_vec(&told);
        let place = |own: &u32| {
            (*own != u32::MAX).then(|| {
                let part = [own & 0xffff, own >> 16].map(|part| part as f32 / 65534.0);
                [0, 1].map(|axis| {
                    basin.corner[axis] + part[axis] * basin.size[axis] as f32 * basin.cell
                })
            })
        };
        told.chunks(basin.grains)
            .map(|step| step.iter().map(place).collect())
            .collect()
    }
}

fn download(gpu: &Gpu, buffer: &gpu::Buffer, bytes: u64) -> Vec<u8> {
    let staging = gpu.create_storage(Purpose::Simulation, bytes).unwrap();
    let mut work = gpu.computation().unwrap();
    let whole = |buffer| Slice { buffer, offset: 0 };
    work.copy(whole(buffer), whole(&staging), bytes).unwrap();
    let told = work.download(whole(&staging), bytes).unwrap();
    let submission = work.submit().unwrap();
    told.read(gpu, submission, Duration::from_secs(20))
        .unwrap()
        .to_vec()
}

fn glass() -> Vec<Thing> {
    vec![
        wall([0.1, 4.0], [-2.0, 3.0]),
        wall([0.1, 4.0], [2.0, 3.0]),
        wall([4.1, 0.2], [0.0, 5.0]),
    ]
}

/// Высота поверхности в этой полосе: одинокие капли её не меняют.
fn surface(grains: &[Option<[f32; 2]>], across: std::ops::Range<f32>) -> f32 {
    let mut heights: Vec<f32> = grains
        .iter()
        .flatten()
        .filter(|[x, _]| across.contains(x))
        .map(|[_, y]| *y)
        .collect();
    heights.sort_by(f32::total_cmp);
    heights[heights.len() / 400]
}

/// Насколько крупинки сдвинулись между двумя записями в среднем.
fn drift(before: &[Option<[f32; 2]>], after: &[Option<[f32; 2]>]) -> f32 {
    let pairs = before.iter().zip(after);
    let gaps: Vec<f32> = pairs
        .filter_map(|(was, now)| {
            let (was, now) = ((*was)?, (*now)?);
            Some((was[0] - now[0]).hypot(was[1] - now[1]))
        })
        .collect();
    gaps.iter().sum::<f32>() / gaps.len() as f32
}

/// Струя наполняет стакан: вода не проходит сквозь стекло в треть клетки, занимает столько места, сколько её налили, и
/// успокаивается ровной.
#[test]
fn a_stream_fills_a_thin_glass_and_nothing_leaks() {
    const POURED: (usize, usize) = (6, 360);
    let gpu = open();
    let thin = CELL * 0.35;
    let walls = vec![
        wall([thin, 6.0], [-2.0, 2.0]),
        wall([thin, 6.0], [2.0, 2.0]),
        wall([4.0 + thin, thin], [0.0, 5.0]),
    ];
    let hold = Hold {
        place: [0.3, -4.0],
        turn: FRAC_PI_2,
    };
    let stream = Stuff {
        stands: [hold; 2],
        lively: 0.05,
        source: Source::Spout {
            width: 0.4,
            speed: 3.0,
        },
        ..water()
    };
    let scene = Scene::of(walls, vec![(stream, Amount::PerStep(POURED.0, POURED.1))]);
    let played = scene.play(&gpu.0, 14.0, 60);
    let last = played.grains.last().unwrap();
    let count = POURED.0 * POURED.1;
    let inside = |[x, y]: &[f32; 2]| x.abs() < 2.0 && *y < 5.0;
    let kept = last.iter().flatten().filter(|own| inside(own)).count();
    assert_eq!(kept, count, "вся вода в стакане");
    let full = count as f32 * Basin::grain_area(CELL) / (4.0 - thin);
    let sides = [surface(last, -1.8..-1.0), surface(last, 1.0..1.8)];
    for level in sides {
        let deep = 5.0 - level;
        assert!(
            (deep / full - 1.0).abs() < 0.06,
            "глубина {deep} вместо {full}"
        );
    }
    assert!((sides[0] - sides[1]).abs() < 0.12, "{sides:?}");
    assert!(played.news.iter().all(|news| news.overflows == 0));
}

/// Плашка вдвое легче воды плавает, погрузившись наполовину, а тяжёлый кубик лежит на дне. Очень лёгкую не трясёт.
#[test]
fn light_things_float_and_heavy_ones_sink() {
    let gpu = open();
    let toy = |sides: [f32; 2], at, weight| Thing {
        outline: Outline::Rectangle { sides },
        at,
        weight,
        is_held: false,
    };
    let things = vec![
        wall([0.4, 5.0], [-4.2, 2.9]),
        wall([0.4, 5.0], [4.2, 2.9]),
        toy([1.6, 0.8], [-2.4, 1.0], 1.0),
        toy([0.7, 0.7], [0.0, 1.0], 6.0),
        toy([1.6, 0.8], [2.4, 1.0], 0.3),
    ];
    let pool = block(
        Stuff {
            lively: 0.05,
            ..water()
        },
        CELL,
        [7.9, 3.0],
        [0.0, 3.9],
    );
    let scene = Scene::of(things, vec![(pool, Amount::AtOnce)]);
    let played = scene.play(&gpu.0, 12.0, 60);
    // Уровень по объёму: вода, половина плашки, весь кубик и та часть лёгкой, что под водой.
    let water = scene.basin().grains as f32 * Basin::grain_area(CELL);
    let level = 5.4 - (water + 0.64 + 0.49 + 0.19) / 8.0;
    let places = &played.states[played.states.len() - 1];
    let sunk = |body: usize, height: f32| {
        let [_, y] = places[body].hold().place;
        (y + height / 2.0 - level) / height
    };
    let half = sunk(2, 0.8);
    assert!((0.35..0.65).contains(&half), "плашка погружена на {half}");
    let light = sunk(4, 0.8);
    // Полклетки — это 0,07 высоты плашки: точнее сетка уровня не знает.
    assert!((-0.05..0.3).contains(&light), "лёгкая погружена на {light}");
    let [_, bottom] = places[3].hold().place;
    assert!(bottom + 0.35 > 5.2, "кубик на дне: {bottom}");
    let before = &played.states[played.states.len() - 2];
    for body in [2, 4] {
        let [was, is] = [before, places].map(|states| states[body].hold().place);
        let gone = (was[0] - is[0]).hypot(was[1] - is[1]);
        assert!(gone < 0.2, "{body} качается: за секунду ушло на {gone}");
    }
}

/// Песок ложится откосом и замирает, вода растекается, а сквозь того, с кем не сталкиваются, проходят обе.
#[test]
fn sand_rests_in_a_pile_and_water_spreads() {
    let gpu = open();
    let deep = |stuff: Stuff, seconds: f32| {
        let own = block(stuff, CELL, [2.0, 3.0], [0.0, 3.9]);
        let scene = Scene::of(
            vec![wall([0.5, 0.5], [8.0, -4.0])],
            vec![(own, Amount::AtOnce)],
        );
        let played = scene.play(&gpu.0, seconds, 30);
        let [.., before, last] = &played.grains[..] else {
            panic!("сыграно мало");
        };
        (5.4 - surface(last, -0.3..0.3), drift(before, last))
    };
    let (pile, creep) = deep(sand(), 5.0);
    assert!(pile > 0.8, "куча высотой {pile}");
    assert!(creep < 0.01, "песок ползёт: {creep}");
    // Воды здесь на треть клетки кадра в глубину, но она ещё плещется.
    let calm = Stuff {
        lively: 0.05,
        ..water()
    };
    let (pool, _) = deep(calm, 15.0);
    assert!(pool < 0.8, "вода стоит горой: {pool}");
}

/// Упавший с высоты песок гасит удар: не отскакивает и не оставляет внутри кучи пустот.
#[test]
fn falling_sand_lands_dead_and_packs() {
    let gpu = open();
    let own = block(sand(), CELL, [3.0, 2.0], [0.0, -1.0]);
    let scene = Scene::of(
        vec![wall([0.5, 0.5], [8.0, -4.0])],
        vec![(own, Amount::AtOnce)],
    );
    let played = scene.play(&gpu.0, 3.0, 6);
    // Середина всего песка: после удара о дно она больше не поднимается.
    let middles = played.grains.iter().map(|grains| {
        let heights: Vec<f32> = grains.iter().flatten().map(|at| at[1]).collect();
        heights.iter().sum::<f32>() / heights.len() as f32
    });
    let mut lowest = f32::MIN;
    for middle in middles {
        assert!(
            middle > lowest - 0.05,
            "песок отскочил: {lowest} → {middle}"
        );
        lowest = lowest.max(middle);
    }
    // Клетки в середине кучи у самого дна заполнены все.
    let last = played.grains.last().unwrap();
    for column in -5..5 {
        for row in 0..4 {
            let corner = [column as f32 * 0.2, 5.4 - 0.2 * (row + 1) as f32];
            let inside = |at: &&[f32; 2]| (0..2).all(|i| (0.0..0.2).contains(&(at[i] - corner[i])));
            let count = last.iter().flatten().filter(inside).count();
            assert!(count > 0, "пусто у {corner:?}");
        }
    }
}

/// Снег раскалывается, глина помнит вмятину, желе возвращается к своей форме.
#[test]
fn every_kind_keeps_its_own_shape() {
    let gpu = open();
    let height = |stuff: Stuff| {
        let own = block(stuff, CELL, [2.0, 2.0], [0.0, 3.0]);
        let scene = Scene::of(
            vec![wall([0.5, 0.5], [8.0, -4.0])],
            vec![(own, Amount::AtOnce)],
        );
        let played = scene.play(&gpu.0, 4.0, 60);
        5.4 - surface(played.grains.last().unwrap(), -0.5..0.5)
    };
    let [spring, soft, honey] = [jelly(), clay(), honey()].map(height);
    // Под своей тяжестью оно чуть оседает.
    assert!((1.7..2.1).contains(&spring), "желе высотой {spring}");
    assert!((0.9..1.9).contains(&soft), "глина высотой {soft}");
    assert!(honey < 0.8, "мёд стоит горой: {honey}");
}

/// Одни и те же шаги дают одни и те же места, какими порциями их ни отправляй и сколько ни перематывай.
#[test]
fn the_same_steps_give_the_same_places() {
    let gpu = open();
    let own = block(water(), CELL, [2.0, 3.0], [0.0, 2.0]);
    let toy = Thing {
        outline: Outline::Rectangle { sides: [0.8, 0.5] },
        at: [0.3, -1.0],
        weight: 1.0,
        is_held: false,
    };
    let scene = Scene::of(vec![toy], vec![(own, Amount::AtOnce)]);
    let steps: Vec<Step> = (0..90).map(|number| scene.step(number)).collect();
    let mut solver = scene.solver(&gpu.0);
    let run = |solver: &mut Solver, steps: &[Step], portion: usize| {
        let reel = scene.reel(&gpu.0, steps.len());
        for (number, some) in steps.chunks(portion).enumerate() {
            let batch = solver.run(some, &reel, number * portion).unwrap();
            batch.wait(&gpu.0).unwrap();
        }
        scene.places(&gpu.0, &reel, steps.len())
    };
    let first = run(&mut solver, &steps[..60], 60);
    let kept = solver.keep().unwrap();
    let rest = run(&mut solver, &steps[60..], 7);
    solver.rewind(Some(kept));
    assert!(
        run(&mut solver, &steps[60..], 30) == rest,
        "после снимка всё иначе"
    );
    solver.rewind(None);
    assert!(
        run(&mut solver, &steps[..60], 13) == first,
        "с начала всё иначе"
    );
    assert!(drift(&first[0], &first[59]) > 0.5, "вода и правда падала");
}

/// Вещество проходит сквозь того, с кем его развели, и толкает того, кого ведёт анимация, не сдвигая его.
#[test]
fn strangers_let_it_through() {
    let gpu = open();
    let shelf = || vec![wall([4.0, 0.3], [0.0, 2.0])];
    let own = || block(water(), CELL, [1.0, 1.0], [0.0, 0.0]);
    let below = |scene: Scene| {
        let played = scene.play(&gpu.0, 1.0, 60);
        let last = played.grains.last().unwrap();
        assert_eq!(played.states[0][0].hold().place, [0.0, 2.0]);
        last.iter()
            .flatten()
            .filter(|[x, y]| *y > 2.2 && x.abs() < 1.5)
            .count()
    };
    let mut scene = Scene::of(shelf(), vec![(own(), Amount::AtOnce)]);
    assert_eq!(below(scene), 0);
    scene = Scene::of(shelf(), vec![(own(), Amount::AtOnce)]);
    scene.strangers = vec![(0, 1)];
    assert!(below(scene) > 100);
}

/// Вещество внутри формы появляется только там, где форма есть, а ветер сдувает его с поверхности.
#[test]
fn a_shape_of_sand_is_blown_away() {
    let gpu = open();
    let outline = Outline::Rings(vec![vec![[-1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]]);
    let form = Form::new(&outline).unwrap();
    let middle = form.middle();
    let row = (2.0 / (CELL * 0.5)) as u32 + 1;
    let own = Stuff {
        source: Source::Form {
            form: 0,
            corner: [-1.0 - middle[0], -1.0 - middle[1]],
            sides: [2.0; 2],
            laid: Laid::Rows(row),
        },
        grains: 0..(row * row) as usize,
        stands: [Hold {
            place: [0.0, 4.0],
            turn: 0.0,
        }; 2],
        ..sand()
    };
    let mut scene = Scene::of(
        vec![Thing {
            outline,
            at: [0.0, 4.0],
            weight: 1.0,
            is_held: true,
        }],
        vec![(own, Amount::AtOnce)],
    );
    // Само тело веществу не мешает: оно из него и сделано.
    scene.strangers = vec![(0, 1)];
    let calm = scene.play(&gpu.0, 2.0, 1);
    let born: Vec<[f32; 2]> = calm.grains[0].iter().flatten().copied().collect();
    let half = 2.0 / Basin::grain_area(CELL);
    assert!(
        (born.len() as f32 / half - 1.0).abs() < 0.1,
        "{} из {half}",
        born.len()
    );
    assert!(
        born.iter()
            .all(|[x, y]| *y - 4.0 + middle[1] >= x + middle[0] - 0.1)
    );
    scene.wind = [16.0, 0.0];
    let windy = scene.play(&gpu.0, 2.0, 60);
    let middle_of = |played: &Played| {
        let last: Vec<f32> = played
            .grains
            .last()
            .unwrap()
            .iter()
            .flatten()
            .map(|own| own[0])
            .collect();
        last.iter().sum::<f32>() / last.len() as f32
    };
    assert!(middle_of(&windy) > middle_of(&calm) + 0.4);
}

#[test]
fn wrong_worlds_are_refused() {
    let gpu = open();
    let own = block(water(), CELL, [1.0, 1.0], [0.0, 0.0]);
    let scene = Scene::of(
        vec![wall([1.0, 1.0], [0.0, 4.0])],
        vec![(own, Amount::AtOnce)],
    );
    let mut solver = scene.solver(&gpu.0);
    let bare = Reel::new(&gpu.0, 1, 1, 0).unwrap();
    assert!(
        solver.run(&[scene.step(0)], &bare, 0).is_err(),
        "лента без крупинок"
    );
    let reel = scene.reel(&gpu.0, 1);
    let mut step = scene.step(0);
    step.stuffs[0].grains.end += 1;
    assert!(solver.run(&[step], &reel, 0).is_err(), "лишняя крупинка");
    let mut step = scene.step(0);
    step.stuffs.clear();
    assert!(
        solver.run(&[step], &reel, 0).is_err(),
        "нет записи о веществе"
    );
    assert!(solver.run(&[scene.step(0)], &reel, 0).is_ok());
}

/// Кадры крупно: смотреть глазами. `MATTER_FRAMES=папка cargo test … matter_frames -- --ignored`
#[test]
#[ignore = "рисует картинки, а не проверяет"]
fn matter_frames() {
    let gpu = open();
    let folder = std::path::PathBuf::from(std::env::var("MATTER_FRAMES").unwrap());
    let only = std::env::var("MATTER_ONLY").ok();
    let spout = |stuff: Stuff, place: [f32; 2]| {
        let hold = Hold {
            place,
            turn: FRAC_PI_2,
        };
        Stuff {
            stands: [hold; 2],
            ..stuff
        }
    };
    let toy = |sides: [f32; 2], at, weight| Thing {
        outline: Outline::Rectangle { sides },
        at,
        weight,
        is_held: false,
    };
    let mut scenes: Vec<(&str, Scene)> = vec![
        (
            "glass",
            Scene::of(
                glass(),
                vec![(spout(water(), [0.0, -4.0]), Amount::PerStep(20, 240))],
            ),
        ),
        (
            "float",
            Scene::of(
                [
                    glass(),
                    vec![
                        toy([1.2, 0.6], [-0.8, -2.0], 1.0),
                        toy([0.6, 0.6], [1.0, -2.0], 5.0),
                    ],
                ]
                .into_iter()
                .flatten()
                .collect(),
                vec![(block(water(), CELL, [3.8, 2.6], [0.0, 3.5]), Amount::AtOnce)],
            ),
        ),
    ];
    let snow = |crush: f32, split: f32, shear: f32| Stuff {
        build: Build::Snow {
            shear,
            crush,
            split,
            harden: 10.0,
        },
        ..snow()
    };
    let clay = |hold: f32| Stuff {
        build: Build::Plastic { shear: 0.3, hold },
        ..clay()
    };
    for (name, stuff) in [
        ("water", water()),
        ("honey", honey()),
        ("sand", sand()),
        ("snow-a", snow(0.03, 0.015, 0.45)),
        ("snow-b", snow(0.05, 0.03, 0.45)),
        ("snow-c", snow(0.03, 0.05, 0.6)),
        ("jelly", jelly()),
        ("clay-a", clay(0.05)),
        ("clay-b", clay(0.1)),
        ("clay-c", clay(0.2)),
    ] {
        let own = block(stuff, CELL, [3.0, 4.0], [0.0, 0.0]);
        scenes.push((
            name,
            Scene::of(
                vec![wall([1.0, 1.0], [2.0, 4.9])],
                vec![(own, Amount::AtOnce)],
            ),
        ));
    }
    for (name, scene) in scenes {
        if only
            .as_ref()
            .is_some_and(|only| !name.starts_with(only.as_str()))
        {
            continue;
        }
        let started = std::time::Instant::now();
        let played = scene.play(&gpu.0, 6.0, 20);
        let overflows: u32 = played.news.iter().map(|news| news.overflows).sum();
        let last = played.news.last().unwrap().flowing;
        println!(
            "{name}: {:?}, крупинок {}, переполнений {overflows}, в конце {last}",
            started.elapsed(),
            scene.basin().grains
        );
        for (number, grains) in played.grains.iter().enumerate() {
            let states = &played.states[number];
            draw(
                &folder.join(format!("{name}-{number:02}.ppm")),
                &scene,
                grains,
                states,
            );
        }
    }
}

fn draw(path: &std::path::Path, scene: &Scene, grains: &[Option<[f32; 2]>], states: &[State]) {
    const SCALE: f32 = 32.0;
    let size = FRAME.map(|half| (half * 2.0 * SCALE) as usize);
    let mut pixels = vec![[0_u8; 3]; size[0] * size[1]];
    let mut paint = |[x, y]: [f32; 2], color: [u8; 3]| {
        let at = [x + FRAME[0], y + FRAME[1]].map(|side| (side * SCALE) as i64);
        if (0..size[0] as i64).contains(&at[0]) && (0..size[1] as i64).contains(&at[1]) {
            pixels[at[1] as usize * size[0] + at[0] as usize] = color;
        }
    };
    for (thing, state) in scene.things.iter().zip(states) {
        let Outline::Rectangle { sides } = thing.outline else {
            continue;
        };
        let hold = state.hold();
        let (sin, cos) = hold.turn.sin_cos();
        let steps = sides.map(|side| (side * SCALE * 1.5) as i32);
        for x in 0..=steps[0] {
            for y in 0..=steps[1] {
                let own = [
                    (x as f32 / steps[0] as f32 - 0.5) * sides[0],
                    (y as f32 / steps[1] as f32 - 0.5) * sides[1],
                ];
                paint(
                    [
                        hold.place[0] + own[0] * cos - own[1] * sin,
                        hold.place[1] + own[0] * sin + own[1] * cos,
                    ],
                    [240, 120, 60],
                );
            }
        }
    }
    for grain in grains.iter().flatten() {
        paint(*grain, [90, 170, 250]);
    }
    let mut bytes = format!("P6 {} {} 255\n", size[0], size[1]).into_bytes();
    bytes.extend(pixels.iter().flatten());
    std::fs::write(path, bytes).unwrap();
}

/// Сколько стоит секунда расчёта. `cargo test --release -p physics --test matter matter_cost -- --ignored --nocapture`
#[test]
#[ignore = "замер, а не проверка"]
fn matter_cost() {
    let gpu = open();
    for (name, stuff) in [("вода", water()), ("песок", sand())] {
        for (detail, sides) in [
            (96.0, [18.0, 2.0]),
            (96.0, [18.0, 9.0]),
            (192.0, [18.0, 9.0]),
        ] {
            let cell = 10.8 / detail;
            let mut scene = Scene::of(
                (0..40)
                    .map(|number| {
                        wall(
                            [0.5, 0.5],
                            [(number % 10) as f32 * 1.8 - 8.0, (number / 10) as f32 * 1.5],
                        )
                    })
                    .collect(),
                vec![(
                    block(stuff.clone(), cell, sides, [0.0, 0.0]),
                    Amount::AtOnce,
                )],
            );
            scene.cell = cell;
            let steps: Vec<Step> = (0..60).map(|number| scene.step(number)).collect();
            let mut solver = scene.solver(&gpu.0);
            let reel = scene.reel(&gpu.0, 60);
            let mut times = Vec::new();
            for (number, portion) in steps.chunks(2).enumerate() {
                let started = std::time::Instant::now();
                let batch = solver.run(portion, &reel, number * 2).unwrap();
                batch.wait(&gpu.0).unwrap();
                times.push(started.elapsed().as_secs_f64() * 500.0);
            }
            times.sort_by(f64::total_cmp);
            let basin = scene.basin();
            println!(
                "{name}, сетка {detail}, крупинок {}, мелких шагов {}: {:.1} мс на шаг",
                basin.grains,
                basin.shares,
                times[times.len() / 2]
            );
        }
    }
}

/// Круг наливают изнутри снизу вверх, качают из стороны в сторону, а потом клип вещества кончается.
#[test]
fn a_vessel_fills_from_the_bottom_holds_and_empties() {
    const RADIUS: f32 = 2.0;
    const FILLS: usize = 60;
    const STEPS: usize = 240;
    let gpu = open();
    let pitch = CELL * 0.5;
    let row = (2.0 * RADIUS / pitch) as usize;
    let whole = row * row / 2;
    let ball = Thing {
        outline: Outline::Disc { radius: RADIUS },
        at: [0.0; 2],
        weight: 1.0,
        is_held: true,
    };
    let filled = Stuff {
        source: Source::Form {
            form: 0,
            corner: [-RADIUS; 2],
            sides: [RADIUS * 2.0; 2],
            laid: Laid::Rising {
                row: row as u32,
                born: 0,
            },
        },
        vessel: Some(0),
        lively: 0.2,
        grains: 0..whole,
        ..water()
    };
    let mut scene = Scene::of(vec![ball], vec![(filled, Amount::AtOnce)]);
    let at = |step: usize| {
        let swing = if step < 90 {
            0.0
        } else {
            (step - 90) as f32 * 0.07
        };
        Hold {
            place: [swing.sin() * 1.5, 0.0],
            turn: swing.sin() * 0.5,
        }
    };
    let steps: Vec<Step> = (0..STEPS)
        .map(|number| {
            let mut step = scene.step(number);
            let stands = [at(number), at(number + 1)];
            step.moments[0].motion = Motion::Held {
                from: stands[0],
                to: stands[1],
            };
            let poured = |step: usize| whole * step.min(FILLS) / FILLS;
            step.stuffs[0].grains = poured(number)..poured(number + 1);
            step.stuffs[0].stands = stands;
            step.stuffs[0].is_gone = number + 1 == STEPS;
            step
        })
        .collect();
    let mut solver = scene.solver(&gpu.0);
    let reel = scene.reel(&gpu.0, STEPS);
    for (number, portion) in steps.chunks(30).enumerate() {
        let batch = solver.run(portion, &reel, number * 30).unwrap();
        batch.wait(&gpu.0).unwrap();
    }
    let told = scene.places(&gpu.0, &reel, STEPS);
    let alive = |step: usize| told[step].iter().flatten().count();
    // Налито полкруга: снаружи круга крупинок не появилось.
    let half = std::f32::consts::PI * RADIUS * RADIUS / 2.0 / (pitch * pitch);
    let share = alive(FILLS) as f32 / half;
    assert!((0.95..1.05).contains(&share), "налито {share}");
    // Поверхность стоит посередине, на полпути — ниже, а на дно вода не ссыпается с высоты.
    let level = surface(&told[FILLS + 25], -1.0..1.0);
    assert!(level.abs() < 0.25, "уровень {level}");
    assert!(surface(&told[FILLS / 2], -0.5..0.5) > 0.5);
    // Сколько ни качай, всё внутри.
    for step in [100, 140, 180, 220, STEPS - 2] {
        assert_eq!(alive(step), alive(FILLS), "шаг {step}");
        let middle = at(step + 1).place;
        let far = told[step].iter().flatten();
        let far = far.map(|[x, y]| (x - middle[0]).hypot(y - middle[1]));
        let farthest = far.fold(0.0, f32::max);
        assert!(farthest < RADIUS + 0.02, "шаг {step}: {farthest}");
    }
    assert_eq!(alive(STEPS - 1), 0, "клип кончился, а вода осталась");
    // Отпечатки шагов различают вещество: иначе правка потока осталась бы незамеченной.
    let print = scene.step(1).print();
    scene.stuffs[0].0.weight = 3.0;
    assert_ne!(print, scene.step(1).print());
}

/// Отпущенный сосуд падает вместе с тем, что в нём налито, и тяжелее от этого не проваливается.
#[test]
fn a_falling_vessel_carries_what_is_inside() {
    let gpu = open();
    let pitch = CELL * 0.5;
    let row = (3.0 / pitch) as usize;
    let whole = row * row / 2;
    let filled = Stuff {
        source: Source::Form {
            form: 0,
            corner: [-1.5; 2],
            sides: [3.0; 2],
            laid: Laid::Rising {
                row: row as u32,
                born: 0,
            },
        },
        vessel: Some(0),
        grains: 0..whole,
        ..water()
    };
    let glass = Thing {
        outline: Outline::Rectangle { sides: [3.0; 2] },
        at: [0.0, 0.0],
        weight: 1.0,
        is_held: false,
    };
    let scene = Scene::of(vec![glass], vec![(filled, Amount::AtOnce)]);
    let played = scene.play(&gpu.0, 3.0, 30);
    let last = played.states.last().unwrap()[0].hold();
    assert!((last.place[1] - 3.9).abs() < 0.1, "стоит на {:?}", last);
    let grains = played.grains.last().unwrap();
    let inside = grains
        .iter()
        .flatten()
        .filter(|[x, y]| (x - last.place[0]).abs() < 1.52 && (y - last.place[1]).abs() < 1.52);
    assert_eq!(inside.count(), whole);
}

/// Миру из одного вещества тела не нужны.
#[test]
fn matter_flows_without_any_body() {
    let gpu = open();
    let box_ = block(water(), CELL, [2.0, 2.0], [0.0, 0.0]);
    let count = box_.grains.len();
    let scene = Scene::of(Vec::new(), vec![(box_, Amount::AtOnce)]);
    let played = scene.play(&gpu.0, 1.0, 20);
    let last = played.grains.last().unwrap();
    assert_eq!(last.iter().flatten().count(), count);
    assert!(last.iter().flatten().all(|[_, y]| *y > 2.0));
}

/// Плашка легла на сухое дно плоско, и только потом пришла вода: лёгкая всплывает, тяжёлая остаётся.
#[test]
fn a_light_plate_rises_from_a_dry_bottom() {
    let gpu = open();
    for (weight, floats) in [(1.0, true), (3.0, false)] {
        let plate = Thing {
            outline: Outline::Rectangle { sides: [1.4, 0.6] },
            at: [0.0, 4.6],
            weight,
            is_held: false,
        };
        let mut things = glass();
        things.push(plate);
        let hold = Hold {
            place: [-1.5, 0.0],
            turn: FRAC_PI_2,
        };
        let stream = Stuff {
            stands: [hold; 2],
            lively: 0.05,
            source: Source::Spout {
                width: 0.5,
                speed: 3.0,
            },
            ..water()
        };
        let scene = Scene::of(things, vec![(stream, Amount::PerStep(8, 240))]);
        let played = scene.play(&gpu.0, 12.0, 60);
        let place = played.states.last().unwrap()[3].hold().place;
        let level = surface(played.grains.last().unwrap(), -1.8..1.8);
        if floats {
            assert!((place[1] - level).abs() < 0.3, "{place:?}, вода на {level}");
        } else {
            assert!((place[1] - 4.6).abs() < 0.05, "{place:?}");
        }
    }
}
