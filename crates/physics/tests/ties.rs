//! Связи на настоящем Vulkan со строгой проверкой: верёвка, пружина, шарнир, мотор, ткань и мягкое тело.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use gpu::{Gpu, Validation};
use physics::*;
use std::time::Duration;

const GRAVITY: f32 = 10.0;

/// Видеокарта теста. При уничтожении проверяет, что нарушений Vulkan не было.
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

type Script = Box<dyn Fn(usize, &mut Step)>;

const FREE: Moment = Moment {
    motion: Motion::Free,
    edges: [false; 4],
    sizes: [1.0; 2],
    turns: Turns::Freely,
    friction: 0.5,
    bounce: 0.0,
    weight: 1.0,
    windage: 1.0,
    thickness: 0.0,
    frame: [Hold {
        place: [0.0; 2],
        turn: 0.0,
    }; 2],
    living: None,
    fragile: None,
};

/// Сцена из твёрдых тел и связанных узелков. Ось Y смотрит вниз.
struct Scene {
    forms: Vec<Form>,
    bodies: Vec<Body>,
    /// По записи на тело или предмет из узелков и место, где его отпускают.
    moments: Vec<(Moment, Hold)>,
    ties: Vec<Tie>,
    pieces: Vec<Piece>,
    strangers: Vec<(usize, usize)>,
    weather: Step,
    script: Script,
}

fn hold(x: f32, y: f32) -> Hold {
    Hold {
        place: [x, y],
        turn: 0.0,
    }
}

impl Scene {
    fn new() -> Self {
        Self {
            forms: Vec::new(),
            bodies: Vec::new(),
            moments: Vec::new(),
            ties: Vec::new(),
            pieces: Vec::new(),
            strangers: Vec::new(),
            weather: Step {
                gravity: [0.0, GRAVITY],
                wind: [0.0; 2],
                drag: 0.0,
                edges: Edges {
                    bottom: 5.0,
                    top: -40.0,
                    left: -20.0,
                    right: 20.0,
                },
                forces: Vec::new(),
                swirl: [0.0; 3],
                is_stirred: false,
                moments: Vec::new(),
                bonds: Vec::new(),
                anchors: Vec::new(),
                stuffs: Vec::new(),
                gases: Vec::new(),
                age: 0.0,
                ripples: Vec::new(),
            },
            script: Box::new(|_, _| {}),
        }
    }

    fn put(&mut self, outline: &Outline, at: Hold) -> usize {
        self.forms.push(Form::new(outline).unwrap());
        let number = self.moments.len();
        self.bodies
            .push(Body::solid(self.forms.len() - 1, number, number));
        self.moments.push((FREE, at));
        self.bodies.len() - 1
    }

    fn bond(&mut self, bond: Bond) -> usize {
        self.weather.bonds.push(bond);
        self.weather.bonds.len() - 1
    }

    fn anchor(&mut self, at: [f32; 2]) -> End {
        self.weather.anchors.push([at; 2]);
        End::Anchor(self.weather.anchors.len() - 1)
    }

    /// Узелки нового предмета в этих точках. Вместе весят `mass`.
    fn knots(&mut self, spots: &[[f32; 2]], (radius, mass): (f32, f32), depth: Depth) -> usize {
        self.forms
            .push(Form::knot(radius, mass / spots.len() as f32));
        let (first, own) = (self.bodies.len(), self.moments.len());
        let moment = Moment {
            windage: mass / spots.len() as f32,
            ..FREE
        };
        self.moments.push((moment, hold(0.0, 0.0)));
        self.strangers.push((own, own));
        let form = self.forms.len() - 1;
        self.bodies.extend(spots.iter().map(|spot| Body {
            form,
            clip: own,
            moment: own,
            knot: Some(Knot {
                spot: *spot,
                puff: [0.0; 2],
                is_pinned: Pinned::No,
                depth,
                around: [None; 4],
            }),
        }));
        first
    }

    /// Верёвка по прямой из `from` в `to`. Концы держатся за `ends`: `None` — свободен.
    fn rope(
        &mut self,
        ([ax, ay], [bx, by]): ([f32; 2], [f32; 2]),
        links: usize,
        ends: [Option<End>; 2],
        bond: Bond,
    ) -> std::ops::Range<usize> {
        // Где верёвка держится, узелка нет.
        let [skip, drop] = [0, 1].map(|end| usize::from(ends[end].is_some()));
        let spots: Vec<[f32; 2]> = (skip..=links - drop)
            .map(|number| {
                let part = number as f32 / links as f32;
                [ax + (bx - ax) * part, ay + (by - ay) * part]
            })
            .collect();
        let first = self.knots(&spots, (0.03, 0.05), Depth::Flat);
        let knots = first..first + spots.len();
        let bond = self.bond(bond);
        let length = (bx - ax).hypot(by - ay) / links as f32;
        let start = self.ties.len();
        let mut tie = |body: usize, arm, other| {
            self.ties.push(Tie {
                body,
                arm,
                other,
                kind: TieKind::Holds,
                length,
                bond,
            });
        };
        let to = |body| End::Body {
            body,
            arm: [0.0; 2],
        };
        match ends[0] {
            Some(End::Body { body, arm }) => tie(body, arm, to(knots.start)),
            Some(anchor @ End::Anchor(_)) => tie(knots.start, [0.0; 2], anchor),
            None => {}
        }
        for knot in knots.start..knots.end - 1 {
            tie(knot, [0.0; 2], to(knot + 1));
        }
        if let Some(end) = ends[1] {
            tie(knots.end - 1, [0.0; 2], end);
        }
        self.pieces.push(Piece {
            knots: knots.clone(),
            kind: PieceKind::Cord {
                ties: start..self.ties.len(),
            },
        });
        knots
    }

    fn step(&self, number: usize) -> Step {
        let mut step = self.weather.clone();
        step.moments = self.moments.iter().map(|(moment, _)| *moment).collect();
        if number == 0 {
            for (moment, (_, from)) in step.moments.iter_mut().zip(&self.moments) {
                moment.motion = Motion::Released {
                    from: *from,
                    how: Release::AtRest,
                    launch: [0.0; 3],
                };
            }
        }
        (self.script)(number, &mut step);
        step
    }

    fn solver(&self, gpu: &Gpu) -> Result<Solver> {
        let setup = Setup {
            forms: &self.forms,
            bodies: &self.bodies,
            strangers: &self.strangers,
            ties: &self.ties,
            pieces: &self.pieces,
            ..Default::default()
        };
        Solver::new(&Programs::build(gpu).unwrap(), &setup)
    }

    fn play(&self, gpu: &Strict, seconds: f32) -> Vec<Vec<State>> {
        let count = (seconds * STEPS_PER_SECOND as f32).round() as usize;
        let steps: Vec<Step> = (0..count).map(|number| self.step(number)).collect();
        let mut solver = self.solver(&gpu.0).unwrap();
        common::played(&gpu.0, &mut solver, self.bodies.len(), &steps).0
    }
}

fn place(state: &State) -> [f32; 2] {
    state.hold().place
}

fn far([ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> f32 {
    (ax - bx).hypot(ay - by)
}

fn length_of(states: &[State]) -> f32 {
    states
        .windows(2)
        .map(|pair| far(place(&pair[0]), place(&pair[1])))
        .sum()
}

fn sign() -> Outline {
    Outline::Rectangle { sides: [2.0, 1.0] }
}

/// Гвозди развели дальше, чем верёвке хватает длины. Она растягивается ровно и стоит, а не мечется в поисках места.
#[test]
fn a_rope_pulled_too_far_apart_stretches_evenly() {
    const LINKS: usize = 40;
    let gpu = open();
    let mut scene = Scene::new();
    let [near, away] = [[-2.0, 0.0], [2.0, 0.0]].map(|at| scene.anchor(at));
    let ends = [Some(near), Some(away)];
    let rope = scene.rope(([-2.0, 0.0], [2.0, 0.0]), LINKS, ends, Bond::RIGID);
    // За секунду второй гвоздь уезжает на треть длины.
    scene.script = Box::new(|number, step| {
        let at = |number: usize| 2.0 + 1.3 * (number as f32 / STEPS_PER_SECOND as f32).min(1.0);
        step.anchors[1] = [[at(number), 0.0], [at(number + 1), 0.0]];
    });
    let states = scene.play(&gpu, 3.0);
    let last = &states.last().unwrap()[rope];
    let usual = 5.3 / LINKS as f32;
    for pair in last.windows(2) {
        let link = far(place(&pair[0]), place(&pair[1]));
        assert!(
            (link / usual - 1.0).abs() < 0.1,
            "звено {link}, а не {usual}"
        );
    }
    let before = &states[states.len() - 10][scene.bodies.len() - last.len()..];
    let moved = before.iter().zip(last);
    let moved = moved.map(|(from, to)| far(place(from), place(to)));
    assert!(moved.fold(0.0, f32::max) < 0.02, "мечется");
}

/// Вывеска в сорок раз тяжелее верёвки качается маятником, а верёвка держит длину.
#[test]
fn a_heavy_sign_swings_on_a_light_rope_without_stretching_it() {
    let gpu = open();
    let mut scene = Scene::new();
    let body = scene.put(&sign(), hold(3.0, 0.5));
    let nail = scene.anchor([0.0, 0.0]);
    let end = End::Body {
        body,
        arm: [0.0, -0.5],
    };
    let rope = scene.rope(
        ([0.0, 0.0], [3.0, 0.0]),
        30,
        [Some(nail), Some(end)],
        Bond::RIGID,
    );
    let states = scene.play(&gpu, 4.0);
    let mut lowest = f32::MIN;
    let mut leftmost = f32::MAX;
    for (number, step) in states.iter().enumerate() {
        let length = length_of(&step[rope.clone()]);
        assert!((length - 2.8).abs() < 0.03, "{number}: {length}");
        let first = far(place(&step[rope.start]), [0.0, 0.0]);
        assert!((first - 0.1).abs() < 0.002, "{number}: {first}");
        lowest = lowest.max(place(&step[body])[1]);
        leftmost = leftmost.min(place(&step[body])[0]);
    }
    assert!(lowest > 3.2 && lowest < 3.6, "низ маятника: {lowest}");
    assert!(leftmost < -2.0, "качнулась на другую сторону: {leftmost}");
}

/// Верёвка огибает блок: лёгкий груз едет вверх, тяжёлый — вниз, и длина та же.
#[test]
fn a_rope_over_a_pulley_lets_the_heavy_side_win() {
    let gpu = open();
    let mut scene = Scene::new();
    scene.weather.edges.bottom = 30.0;
    let pulley = scene.put(&Outline::Disc { radius: 1.0 }, hold(0.0, 0.0));
    let square = Outline::Rectangle { sides: [0.6, 0.6] };
    let light = scene.put(&square, hold(-1.035, 3.3));
    let heavy = scene.put(&square, hold(1.035, 3.3));
    scene.moments[heavy].0.weight = 3.0;
    scene.moments[pulley].0.friction = 0.0;
    let top = |body| End::Body {
        body,
        arm: [0.0, -0.3],
    };
    // Уложена поверх блока: вверх, по дуге и вниз.
    let rope = scene.rope(
        ([-1.035, 3.0], [1.035, 3.0]),
        60,
        [Some(top(light)), Some(top(heavy))],
        Bond::RIGID,
    );
    let spots: Vec<[f32; 2]> = (0..=60)
        .map(|number| {
            let whole = 6.0 + std::f32::consts::PI * 1.035;
            let at = number as f32 / 60.0 * whole;
            if at < 3.0 {
                [-1.035, 3.0 - at]
            } else if at > whole - 3.0 {
                [1.035, at - (whole - 3.0)]
            } else {
                let turn = (at - 3.0) / 1.035;
                [-1.035 * turn.cos(), -1.035 * turn.sin()]
            }
        })
        .collect();
    let link = far(spots[0], spots[1]);
    for (body, spot) in scene.bodies[rope.clone()].iter_mut().zip(&spots[1..]) {
        body.knot.as_mut().unwrap().spot = *spot;
    }
    for tie in scene.ties.iter_mut().filter(|tie| tie.length > 0.0) {
        tie.length = link;
    }
    scene.script = Box::new(move |_, step| {
        step.moments[pulley].motion = Motion::Held {
            from: hold(0.0, 0.0),
            to: hold(0.0, 0.0),
        };
    });
    let states = scene.play(&gpu, 0.8);
    let last = states.last().unwrap();
    let (rose, sank) = (3.3 - place(&last[light])[1], place(&last[heavy])[1] - 3.3);
    assert!(rose > 0.8 && sank > 0.8, "{rose} {sank}");
    assert!((rose - sank).abs() < 0.15, "{rose} {sank}");
    for step in &states {
        for knot in &step[rope.clone()] {
            assert!(far(place(knot), [0.0, 0.0]) > 0.97, "{:?}", place(knot));
        }
        let length = length_of(&step[rope.clone()]);
        assert!((length - link * 58.0).abs() < 0.12, "{length}");
    }
}

/// Прочность: под грузом верёвка рвётся один раз, и обе половины живут дальше.
#[test]
fn a_rope_breaks_under_a_load_it_cannot_hold() {
    let gpu = open();
    for (strength, breaks) in [(60.0, false), (10.0, true)] {
        let mut scene = Scene::new();
        let body = scene.put(&sign(), hold(0.0, 2.5));
        let nail = scene.anchor([0.0, 0.0]);
        let end = End::Body {
            body,
            arm: [0.0, -0.5],
        };
        let bond = Bond {
            strength,
            ..Bond::RIGID
        };
        let rope = scene.rope(([0.0, 0.0], [0.0, 2.0]), 20, [Some(nail), Some(end)], bond);
        scene.weather.edges.bottom = 30.0;
        let states = scene.play(&gpu, 1.0);
        let last = states.last().unwrap();
        let sank = place(&last[body])[1] - 2.5;
        assert_eq!(sank > 2.0, breaks, "{strength}: {sank}");
        let torn = last[rope].iter().map(|knot| knot.torn().count_ones());
        assert_eq!(torn.sum::<u32>(), u32::from(breaks), "рвётся в одном месте");
    }
}

/// Пружина качает груз с той частотой, которую ей назвали, какой бы он ни был тяжёлый.
#[test]
fn a_spring_swings_at_its_own_pace() {
    let gpu = open();
    for weight in [0.5, 8.0] {
        let mut scene = Scene::new();
        scene.weather.gravity = [0.0; 2];
        let body = scene.put(&sign(), hold(0.0, 3.0));
        scene.moments[0].0.weight = weight;
        let nail = scene.anchor([0.0, 0.0]);
        let bond = scene.bond(Bond {
            hertz: 1.5,
            ..Bond::RIGID
        });
        scene.ties.push(Tie {
            body,
            arm: [0.0; 2],
            other: nail,
            kind: TieKind::Holds,
            length: 2.0,
            bond,
        });
        let states = scene.play(&gpu, 4.0);
        let heights: Vec<f32> = states
            .iter()
            .map(|step| place(&step[body])[1] - 2.0)
            .collect();
        let crossings = heights
            .windows(2)
            .filter(|pair| pair[0] > 0.0 && pair[1] <= 0.0);
        assert_eq!(crossings.count(), 6, "{weight}");
        assert!(
            heights[200..].iter().any(|height| *height > 0.8),
            "не затухла"
        );
    }
}

/// Мотор раскручивает пропеллер до своей скорости, а слабый не может поднять груз.
#[test]
fn a_motor_turns_what_it_is_strong_enough_to_turn() {
    let gpu = open();
    for (torque, turns) in [(200.0, true), (1.0, false)] {
        let mut scene = Scene::new();
        let blade = Outline::Rectangle { sides: [3.0, 0.4] };
        let body = scene.put(&blade, hold(1.2, 0.0));
        let nail = scene.anchor([0.0, 0.0]);
        let bond = scene.bond(Bond {
            speed: 6.0,
            torque,
            ..Bond::RIGID
        });
        for kind in [TieKind::Holds, TieKind::Turns] {
            scene.ties.push(Tie {
                body,
                arm: [-1.2, 0.0],
                other: nail,
                kind,
                length: 0.0,
                bond,
            });
        }
        let states = scene.play(&gpu, 3.0);
        for step in &states {
            let Hold { place, turn } = step[body].hold();
            let pin = [place[0] - 1.2 * turn.cos(), place[1] - 1.2 * turn.sin()];
            assert!(far(pin, [0.0, 0.0]) < 0.02, "шарнир держит: {pin:?}");
        }
        let turned = states.last().unwrap()[body].hold().turn;
        assert_eq!(turned > 15.0, turns, "{torque}: {turned}");
    }
}

/// Прямоугольная сетка узелков со связями вдоль, поперёк, наискось и через один.
fn cloth(scene: &mut Scene, [columns, rows]: [usize; 2], side: f32, bond: Bond) -> usize {
    let spots: Vec<[f32; 2]> = (0..rows * columns)
        .map(|number| {
            [
                (number % columns) as f32 * side,
                (number / columns) as f32 * side,
            ]
        })
        .collect();
    let first = scene.knots(&spots, (0.05, 2.0), Depth::Deep);
    let bond = scene.bond(bond);
    let at = |column: usize, row: usize| {
        (column < columns && row < rows).then_some(first + row * columns + column)
    };
    for row in 0..rows {
        for column in 0..columns {
            let own = first + row * columns + column;
            let knot = scene.bodies[own].knot.as_mut().unwrap();
            knot.around = [
                column.checked_sub(1).and_then(|column| at(column, row)),
                at(column + 1, row),
                row.checked_sub(1).and_then(|row| at(column, row)),
                at(column, row + 1),
            ];
            let slanted = 2.0_f32.sqrt();
            let back = column.checked_sub(1).and_then(|left| at(left, row + 1));
            for (other, length) in [
                (at(column + 1, row), 1.0),
                (at(column, row + 1), 1.0),
                (at(column + 1, row + 1), slanted),
                (back, slanted),
            ] {
                let Some(body) = other else { continue };
                scene.ties.push(Tie {
                    body: own,
                    arm: [0.0; 2],
                    other: End::Body {
                        body,
                        arm: [0.0; 2],
                    },
                    kind: TieKind::Holds,
                    length: length * side,
                    bond,
                });
            }
        }
    }
    scene.pieces.push(Piece {
        knots: first..first + columns * rows,
        kind: PieceKind::Cloth,
    });
    first
}

/// Флаг за два угла древка: на ветру летит и идёт складками, без ветра висит, а ткань не вытягивается.
#[test]
fn a_flag_flies_in_the_wind_and_hangs_without_it() {
    let gpu = open();
    for wind in [0.0, 14.0] {
        let mut scene = Scene::new();
        let (columns, rows) = (16, 10);
        let first = cloth(&mut scene, [columns, rows], 0.3, Bond::RIGID);
        for row in [0, rows - 1] {
            let knot = scene.bodies[first + row * columns].knot.as_mut().unwrap();
            knot.is_pinned = Pinned::Yes;
        }
        scene.moments[0].0.windage *= 6.0;
        scene.weather.wind = [wind, 0.0];
        scene.weather.drag = 0.03 + 0.06 * wind;
        scene.weather.edges.bottom = 30.0;
        scene.script = Box::new(|number, step| {
            let time = number as f32 / 60.0;
            step.swirl = [time * 5.0, time * -7.0, time * 6.0];
        });
        let states = scene.play(&gpu, 4.0);
        let last = states.last().unwrap();
        let corner = place(&last[first + columns - 1]);
        let top: Vec<State> = last[first..first + columns].to_vec();
        let depths = top.iter().map(State::depth);
        let folds = depths.clone().fold(f32::MIN, f32::max) - depths.fold(f32::MAX, f32::min);
        if wind > 0.0 {
            assert!(corner[0] > 2.5, "летит: {corner:?}");
            assert!(folds > 0.15, "складки: {folds}");
        } else {
            assert!(corner[0] < 1.5 && corner[1] > 2.7, "висит: {corner:?}");
        }
        for step in &states {
            for row in 0..rows {
                let start = first + row * columns;
                for pair in step[start..start + columns].windows(2) {
                    let flat = far(place(&pair[0]), place(&pair[1]));
                    let long = flat.hypot(pair[0].depth() - pair[1].depth());
                    assert!(long < 0.3 * 1.2, "{long}");
                }
            }
        }
    }
}

/// Мягкий квадрат: сетка узелков, которая помнит форму.
fn jelly(scene: &mut Scene, at: [f32; 2], hertz: f32) -> std::ops::Range<usize> {
    let spots: Vec<[f32; 2]> = (0..64)
        .map(|number| {
            [
                (number % 8) as f32 * 0.25 - 0.875,
                (number / 8) as f32 * 0.25 - 0.875,
            ]
        })
        .collect();
    let first = scene.knots(&spots, (0.13, 4.0), Depth::Flat);
    let own = scene.moments.len() - 1;
    scene.moments[own].1.place = at;
    scene.moments[own].0.edges = [true, false, false, false];
    let bond = scene.bond(Bond {
        hertz,
        damping: 0.15,
        ..Bond::RIGID
    });
    let knots = first..first + spots.len();
    scene.pieces.push(Piece {
        knots: knots.clone(),
        kind: PieceKind::Jelly { bond },
    });
    knots
}

fn tall(states: &[State]) -> f32 {
    let heights = states.iter().map(|knot| place(knot)[1]);
    heights.clone().fold(f32::MIN, f32::max) - heights.fold(f32::MAX, f32::min)
}

/// Мягкое тело от удара сплющивается, а потом возвращается к своей форме.
#[test]
fn a_jelly_squashes_and_comes_back() {
    let gpu = open();
    let mut scene = Scene::new();
    let knots = jelly(&mut scene, [0.0, 0.0], 4.0);
    let states = scene.play(&gpu, 6.0);
    let flattest = states
        .iter()
        .map(|step| tall(&step[knots.clone()]))
        .fold(f32::MAX, f32::min);
    assert!(flattest < 1.45, "сплющился: {flattest}");
    let last = &states.last().unwrap()[knots];
    assert!((tall(last) - 1.75).abs() < 0.2, "вернулся: {}", tall(last));
    for knot in last {
        assert!(
            place(knot)[1] < 5.0 && place(knot)[0].abs() < 2.0,
            "{knot:?}"
        );
        assert!(knot.speed()[0].hypot(knot.speed()[1]) < 0.3, "{knot:?}");
    }
}

/// Тяжёлый ящик на мягком: лежит сверху, проминает его и не проваливается. Толчок в обе стороны.
#[test]
fn a_box_rests_on_a_jelly() {
    let gpu = open();
    let mut scene = Scene::new();
    let body = scene.put(&sign(), hold(0.0, 1.0));
    scene.moments[body].0.edges = [true, false, false, false];
    let knots = jelly(&mut scene, [0.0, 4.0], 5.0);
    let states = scene.play(&gpu, 5.0);
    let last = states.last().unwrap();
    let [x, y] = place(&last[body]);
    let top = last[knots.clone()]
        .iter()
        .map(|knot| place(knot)[1])
        .fold(f32::MAX, f32::min);
    assert!(x.abs() < 0.6 && y < 4.0, "{x} {y}");
    assert!(
        (top - 0.13 - (y + 0.5)).abs() < 0.12,
        "лежит на нём: {top} {y}"
    );
    assert!(tall(&last[knots]) < 1.74, "промялся");
}

/// Надули — стал больше, сдули — вернулся.
#[test]
fn a_jelly_puffs_up() {
    let gpu = open();
    let mut scene = Scene::new();
    scene.weather.gravity = [0.0; 2];
    let knots = jelly(&mut scene, [0.0, 0.0], 4.0);
    for body in &mut scene.bodies {
        let knot = body.knot.as_mut().unwrap();
        knot.puff = knot.spot.map(|side| side * 0.5);
    }
    scene.script = Box::new(|number, step| {
        step.bonds[0].puff = f32::from((60..240).contains(&number));
    });
    let states = scene.play(&gpu, 8.0);
    let at = |step: usize| tall(&states[step][knots.clone()]);
    assert!((at(50) - 1.75).abs() < 0.02, "{}", at(50));
    assert!((at(235) - 2.625).abs() < 0.1, "{}", at(235));
    assert!((at(479) - 1.75).abs() < 0.1, "{}", at(479));
}

/// Когда узелков больше, чем помещается в одну группу, считают отдельные проходы. Ответ тот же.
#[test]
fn many_knots_give_the_same_answer_as_few() {
    let gpu = open();
    let build = |more: usize| {
        let mut scene = Scene::new();
        for number in 0..more {
            let far_away = hold(100.0 + number as f32 * 3.0, 0.0);
            scene.put(&Outline::Disc { radius: 0.2 }, far_away);
        }
        let body = scene.put(&sign(), hold(3.0, 0.5));
        let nail = scene.anchor([0.0, 0.0]);
        let end = End::Body {
            body,
            arm: [0.0, -0.5],
        };
        let rope = scene.rope(
            ([0.0, 0.0], [3.0, 0.0]),
            20,
            [Some(nail), Some(end)],
            Bond::RIGID,
        );
        let states = scene.play(&gpu, 1.0);
        let last = states.last().unwrap();
        (place(&last[body]), place(&last[rope.start + 10]))
    };
    let (few, many) = (build(0), build(300));
    assert!(
        far(few.0, many.0) < 1e-3 && far(few.1, many.1) < 1e-3,
        "{few:?} {many:?}"
    );
}

#[test]
fn a_broken_setup_is_refused() {
    let gpu = open();
    let whole = || {
        let mut scene = Scene::new();
        let nail = scene.anchor([0.0, 0.0]);
        scene.rope(([0.0, 0.0], [1.0, 0.0]), 4, [Some(nail), None], Bond::RIGID);
        scene
    };
    assert!(whole().solver(&gpu.0).is_ok());
    let mut lost = whole();
    lost.ties[1].body = 99;
    assert!(lost.solver(&gpu.0).is_err());
    let mut jumbled = whole();
    jumbled.ties.swap(1, 2);
    assert!(jumbled.solver(&gpu.0).is_err());
    let mut orphan = whole();
    orphan.pieces.clear();
    assert!(orphan.solver(&gpu.0).is_err());
    let scene = whole();
    let mut solver = scene.solver(&gpu.0).unwrap();
    let mut step = scene.step(0);
    step.bonds.clear();
    let reel = Reel::new(&gpu.0, scene.bodies.len(), 1, 0).unwrap();
    assert!(solver.run(&[step], &reel, 0).is_err());
}

/// Сколько стоят десять секунд флага, верёвки и мягкой строки. Запускать с `--release -- --ignored --nocapture`.
#[test]
#[ignore = "замер, а не проверка"]
fn ten_seconds_cost() {
    let gpu = open();
    let mut rope = Scene::new();
    let nail = rope.anchor([0.0, 0.0]);
    rope.rope(
        ([0.0, 0.0], [3.0, 0.0]),
        60,
        [Some(nail), None],
        Bond::RIGID,
    );
    let mut flag = Scene::new();
    cloth(&mut flag, [30, 20], 0.2, Bond::RIGID);
    let mut letters = Scene::new();
    for number in 0..10 {
        jelly(&mut letters, [number as f32 * 2.1 - 10.0, 0.0], 5.0);
    }
    for (name, scene) in [
        ("верёвка", rope),
        ("флаг 30×20", flag),
        ("десять мягких букв", letters),
    ] {
        let count = 10 * STEPS_PER_SECOND as usize;
        let steps: Vec<Step> = (0..count).map(|number| scene.step(number)).collect();
        let mut solver = scene.solver(&gpu.0).unwrap();
        let started = std::time::Instant::now();
        common::passed(&gpu.0, &mut solver, scene.bodies.len(), &steps);
        println!(
            "{name}: узелков {}, {:?}",
            scene.bodies.len(),
            started.elapsed()
        );
    }
}

/// Одно и то же дважды даёт одно и то же до последнего знака: в каждом проходе узелок читает только прошлое соседей.
#[test]
fn a_flag_flies_the_same_way_twice() {
    let gpu = open();
    let mut scene = Scene::new();
    let first = cloth(&mut scene, [16, 20], 0.2, Bond::RIGID);
    for row in 0..20 {
        let knot = scene.bodies[first + row * 16].knot.as_mut().unwrap();
        knot.is_pinned = Pinned::Yes;
    }
    scene.weather.wind = [9.0, 0.0];
    scene.weather.drag = 0.5;
    let once = scene.play(&gpu, 1.5);
    assert!(once == scene.play(&gpu, 1.5));
}
