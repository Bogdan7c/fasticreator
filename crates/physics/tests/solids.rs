//! Тела на настоящем Vulkan со строгой проверкой: падают, стоят, отскакивают, засыпают и повторяются.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use gpu::{Gpu, Validation};
use physics::*;
use std::time::Duration;

const GRAVITY: f32 = 10.0;
const DT: f32 = 1.0 / STEPS_PER_SECOND as f32;

/// Видеокарта теста. При уничтожении проверяет, что нарушений Vulkan не было.
struct Strict(Gpu);

impl std::ops::Deref for Strict {
    type Target = Gpu;
    fn deref(&self) -> &Gpu {
        &self.0
    }
}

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

/// Меняет запись шага с таким номером.
type Script = Box<dyn Fn(usize, &mut Step)>;

/// Сцена теста. Ось Y смотрит вниз, земля — нижний край кадра на нуле.
struct Scene {
    forms: Vec<Form>,
    bodies: Vec<(Body, Moment)>,
    start: Vec<Hold>,
    strangers: Vec<(usize, usize)>,
    weather: Step,
    /// Меняет запись шага: ведёт тела, поднимает ветер.
    script: Script,
}

const CALM: Moment = Moment {
    motion: Motion::Free,
    edges: [true, false, false, false],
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

impl Scene {
    fn new() -> Self {
        Self {
            forms: Vec::new(),
            bodies: Vec::new(),
            start: Vec::new(),
            strangers: Vec::new(),
            weather: Step {
                gravity: [0.0, GRAVITY],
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

    fn form(&mut self, outline: &Outline) -> usize {
        self.forms.push(Form::new(outline).unwrap());
        self.forms.len() - 1
    }

    fn put(&mut self, form: usize, place: [f32; 2], turn: f32) -> usize {
        let clip = self.bodies.len();
        self.bodies.push((Body::solid(form, clip, clip), CALM));
        self.start.push(Hold { place, turn });
        clip
    }

    fn steps(&self, range: std::ops::Range<usize>) -> Vec<Step> {
        let step = |number: usize| {
            let mut step = self.weather.clone();
            step.moments = self.bodies.iter().map(|(_, moment)| *moment).collect();
            if number == 0 {
                for (moment, from) in step.moments.iter_mut().zip(&self.start) {
                    moment.motion = Motion::Released {
                        from: *from,
                        how: Release::AtRest,
                        launch: [0.0; 3],
                    };
                }
            }
            (self.script)(number, &mut step);
            step
        };
        range.map(step).collect()
    }

    fn solver(&self, gpu: &Gpu) -> Solver {
        let bodies: Vec<Body> = self.bodies.iter().map(|(body, _)| *body).collect();
        let setup = Setup {
            forms: &self.forms,
            bodies: &bodies,
            strangers: &self.strangers,
            ..Default::default()
        };
        Solver::new(&Programs::build(gpu).unwrap(), &setup).unwrap()
    }

    /// Все состояния за столько секунд.
    fn play(&self, gpu: &Gpu, seconds: f32) -> Vec<Vec<State>> {
        self.play_and_listen(gpu, seconds).0
    }

    fn play_and_listen(&self, gpu: &Gpu, seconds: f32) -> (Vec<Vec<State>>, Vec<News>) {
        let count = (seconds / DT).round() as usize;
        let steps = self.steps(0..count);
        common::played(gpu, &mut self.solver(gpu), self.bodies.len(), &steps)
    }
}

fn boxes(sides: [f32; 2]) -> Outline {
    Outline::Rectangle { sides }
}

fn letter_l() -> Outline {
    Outline::Rings(vec![vec![
        [0.0, 0.0],
        [0.25, 0.0],
        [0.25, 0.75],
        [0.7, 0.75],
        [0.7, 1.0],
        [0.0, 1.0],
    ]])
}

fn place(state: &State) -> [f32; 2] {
    state.hold().place
}

fn fastest(states: &[State]) -> f32 {
    let speeds = states
        .iter()
        .map(|own| own.speed()[0].hypot(own.speed()[1]));
    speeds.fold(0.0, f32::max)
}

#[test]
fn a_body_falls_by_the_law_and_lies_down() {
    let gpu = open();
    let mut scene = Scene::new();
    let square = scene.form(&boxes([1.0, 1.0]));
    scene.put(square, [0.0, -5.5], 0.0);
    let states = scene.play(&gpu, 3.0);
    // За полсекунды — четверть от g.
    let fallen = place(&states[29][0])[1] + 5.5;
    assert!((fallen - 1.25).abs() < 0.05, "{fallen}");
    let last = &states[179][0];
    assert!((place(last)[1] + 0.5).abs() < 0.01, "{last:?}");
    assert_eq!(last.speed(), [0.0, 0.0], "спит");
    // Удар один, снизу, со скоростью падения.
    let hits: Vec<Hit> = states.iter().filter_map(|step| step[0].hit()).collect();
    let hits: Vec<&Hit> = hits.iter().filter(|hit| hit.speed > 2.0).collect();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!((hits[0].speed - 10.0).abs() < 0.5 && hits[0].place[1].abs() < 0.1);
    assert_eq!(hits[0].other, None);
}

#[test]
fn a_column_and_a_pyramid_stand_still() {
    let gpu = open();
    let mut column = Scene::new();
    let square = column.form(&boxes([1.0, 1.0]));
    for row in 0..20 {
        column.put(square, [0.0, -0.5 - row as f32], 0.0);
    }
    let mut pyramid = Scene::new();
    let square = pyramid.form(&boxes([1.0, 1.0]));
    for row in 0..10 {
        for place in 0..10 - row {
            let x = (place as f32 - (10 - row) as f32 / 2.0) * 1.05;
            pyramid.put(square, [x, -0.5 - row as f32], 0.0);
        }
    }
    for scene in [column, pyramid] {
        let states = scene.play(&gpu, 6.0);
        for (state, from) in states.last().unwrap().iter().zip(&scene.start) {
            let [x, y] = place(state);
            assert!(
                (x - from.place[0]).abs() < 0.03 && (y - from.place[1]).abs() < 0.03,
                "{from:?} {state:?}"
            );
        }
        assert_eq!(fastest(states.last().unwrap()), 0.0, "все спят");
    }
}

/// Куча букв: никто ни в ком не застрял, и всё улеглось.
#[test]
fn letters_pile_up_without_sinking_into_each_other() {
    let gpu = open();
    let mut scene = Scene::new();
    let letter = scene.form(&letter_l());
    let ball = scene.form(&Outline::Disc { radius: 0.4 });
    for number in 0..40 {
        let form = if number % 3 == 0 { ball } else { letter };
        let (column, row) = ((number % 5) as f32, (number / 5) as f32);
        scene.put(
            form,
            [column * 1.3 - 2.6 + row * 0.07, -1.5 - row * 1.4],
            number as f32 * 1.7,
        );
    }
    for (_, moment) in &mut scene.bodies {
        moment.edges = [true, false, true, true];
    }
    scene.weather.edges.left = -3.5;
    scene.weather.edges.right = 3.5;
    let states = scene.play(&gpu, 14.0);
    let last = states.last().unwrap();
    assert!(fastest(last) < 0.1, "{}", fastest(last));
    // Общий центр: сорок букв в коробке семь на высоту лежат не выше трёх рядов.
    let height = last.iter().map(|own| -place(own)[1]).sum::<f32>() / 40.0;
    assert!((0.5..2.6).contains(&height), "{height}");
    for state in last {
        let [x, y] = place(state);
        assert!(x.abs() < 3.5 && y < 0.0, "{state:?}");
    }
    // Шары не ближе друг к другу, чем их радиусы.
    let balls: Vec<_> = last.iter().step_by(3).map(place).collect();
    for (number, one) in balls.iter().enumerate() {
        for other in &balls[number + 1..] {
            let far = (one[0] - other[0]).hypot(one[1] - other[1]);
            assert!(far > 0.78, "{far}");
        }
    }
}

#[test]
fn a_ball_bounces_as_high_as_it_is_told() {
    let gpu = open();
    for bounce in [0.0_f32, 0.5, 0.9] {
        let mut scene = Scene::new();
        let ball = scene.form(&Outline::Disc { radius: 0.5 });
        scene.put(ball, [0.0, -5.5], 0.0);
        scene.bodies[0].1.bounce = bounce;
        let states = scene.play(&gpu, 2.0);
        // Выше всего после первого удара, который приходит через секунду.
        let after = states.iter().skip(62).map(|step| -place(&step[0])[1] - 0.5);
        let peak = after.fold(0.0, f32::max);
        let wanted = 5.0 * bounce * bounce;
        assert!(
            (peak - wanted).abs() < 0.12 + wanted * 0.04,
            "{bounce}: {peak} вместо {wanted}"
        );
    }
}

#[test]
fn a_bullet_does_not_fly_through_a_thin_wall() {
    let gpu = open();
    let mut scene = Scene::new();
    let bullet = scene.form(&Outline::Disc { radius: 0.15 });
    let wall = scene.form(&boxes([0.1, 6.0]));
    scene.put(bullet, [-8.0, -3.0], 0.0);
    scene.put(wall, [0.0, -3.0], 0.0);
    scene.script = Box::new(|number, step| {
        let still = |x: f32| Hold {
            place: [x, -3.0],
            turn: 0.0,
        };
        // Разгон: за шаг — на три с лишним единицы, в двадцать раз толще стены.
        if number < 2 {
            step.moments[0].motion = Motion::Held {
                from: still(-8.0 + number as f32 * 3.3),
                to: still(-8.0 + (number + 1) as f32 * 3.3),
            };
        }
        if number == 2 {
            step.moments[0].motion = Motion::Released {
                from: still(-1.4),
                how: Release::KeepsPush,
                launch: [0.0; 3],
            };
        }
        step.moments[1].motion = Motion::Held {
            from: still(0.0),
            to: still(0.0),
        };
    });
    let states = scene.play(&gpu, 0.5);
    for step in &states {
        assert!(place(&step[0])[0] < 0.0, "{:?}", step[0]);
    }
    let hit = states.iter().find_map(|step| step[0].hit()).unwrap();
    assert!(hit.speed > 150.0 && hit.other == Some(1), "{hit:?}");
}

/// На склоне тридцать градусов (тангенс 0,577) при трении 0,7 брусок стоит, а при 0,3 съезжает.
#[test]
fn friction_holds_on_a_slope_or_lets_go() {
    let gpu = open();
    for (friction, slides) in [(0.7, false), (0.3, true)] {
        let mut scene = Scene::new();
        let slope = scene.form(&boxes([20.0, 1.0]));
        let square = scene.form(&boxes([1.0, 1.0]));
        let turn = 30.0_f32.to_radians();
        scene.put(slope, [0.0, -10.0], turn);
        // Над серединой склона, вплотную.
        scene.put(square, [turn.sin() * 1.0, -10.0 - turn.cos() * 1.0], turn);
        for (_, moment) in &mut scene.bodies {
            moment.friction = friction;
        }
        scene.script = Box::new(move |_, step| {
            let still = Hold {
                place: [0.0, -10.0],
                turn,
            };
            step.moments[0].motion = Motion::Held {
                from: still,
                to: still,
            };
        });
        let states = scene.play(&gpu, 1.5);
        let from = scene.start[1].place;
        let [x, y] = place(&states[89][1]);
        let slid = (x - from[0]).hypot(y - from[1]);
        // Ускорение g·(sin − μ·cos) на полутора секундах — два с половиной метра.
        assert_eq!(slid > 1.5, slides, "{friction}: {slid}");
        if !slides {
            assert!(slid < 0.05, "{slid}");
        }
    }
}

/// Рука ведёт полку: брусок едет на ней, а убрали полку — падает, хотя уже спал.
#[test]
fn a_led_shelf_carries_and_wakes() {
    let gpu = open();
    let mut scene = Scene::new();
    let shelf = scene.form(&boxes([4.0, 0.5]));
    let square = scene.form(&boxes([1.0, 1.0]));
    scene.put(shelf, [0.0, -5.0], 0.0);
    scene.put(square, [0.0, -5.75], 0.0);
    scene.script = Box::new(|number, step| {
        let at = |number: usize| Hold {
            place: [(number.clamp(90, 150) - 90) as f32 * 0.03, -5.0],
            turn: 0.0,
        };
        step.moments[0].motion = if number < 200 {
            Motion::Held {
                from: at(number),
                to: at(number + 1),
            }
        } else {
            Motion::Absent
        };
        step.is_stirred = number == 200;
    });
    let states = scene.play(&gpu, 5.0);
    assert_eq!(states[85][1].speed(), [0.0, 0.0], "уснул");
    let carried = place(&states[199][1]);
    assert!((carried[0] - 1.8).abs() < 0.3, "{carried:?}");
    assert!((carried[1] + 5.75).abs() < 0.03, "{carried:?}");
    let fallen = place(&states[299][1])[1];
    assert!((fallen + 0.5).abs() < 0.02, "{fallen}");
}

/// Плашка выросла вдвое: брусок на ней поднялся вместе с краем, а не утонул. И сам он вдвое больше своей формы.
#[test]
fn a_growing_body_lifts_what_lies_on_it() {
    let gpu = open();
    let mut scene = Scene::new();
    let shelf = scene.form(&letter_l());
    let square = scene.form(&boxes([0.5, 0.5]));
    let still = Hold {
        place: [0.0, -5.0],
        turn: 0.0,
    };
    scene.put(shelf, still.place, 0.0);
    // Полка буквы шириной 0,7: брусок стоит на её верхней грани, справа от ножки.
    scene.put(square, [0.0, -8.0], 0.0);
    scene.bodies[1].1.sizes = [2.0; 2];
    scene.script = Box::new(move |number, step| {
        let size = |number: usize| 3.0 + (number.clamp(120, 180) - 120) as f32 * 0.02;
        step.moments[0].motion = Motion::Held {
            from: still,
            to: still,
        };
        step.moments[0].sizes = [size(number), size(number + 1)];
        step.moments[1].turns = Turns::Never;
    });
    let states = scene.play(&gpu, 4.0);
    // Верх буквы над её серединой, в её размерах.
    let top = {
        let form = Form::new(&letter_l()).unwrap();
        form.middle()[1]
    };
    let above = |step: usize| -5.0 - place(&states[step][1])[1] - 0.5;
    assert!(
        (above(115) - top * 3.0).abs() < 0.05,
        "{} {}",
        above(115),
        top * 3.0
    );
    assert!(
        (above(239) - top * 4.2).abs() < 0.05,
        "{} {}",
        above(239),
        top * 4.2
    );
}

/// Тело, которое ждёт удара, висит в воздухе, пока его не тронут; брошенное летит, прямое не вертится.
#[test]
fn a_waiting_body_hangs_until_it_is_touched() {
    let gpu = open();
    let mut scene = Scene::new();
    let square = scene.form(&boxes([1.0, 1.0]));
    for x in [0.0, 6.0, -8.0] {
        scene.put(square, [x, -6.0], 0.0);
    }
    scene.bodies[2].1.turns = Turns::Never;
    scene.script = Box::new(|number, step| {
        if number > 0 {
            return;
        }
        for (body, x, how, launch) in [
            (0, 0.0, Release::WaitsForTouch, [0.0; 3]),
            (1, 6.0, Release::WaitsForTouch, [0.0; 3]),
            (2, -8.0, Release::AtRest, [16.0, -2.0, 9.0]),
        ] {
            step.moments[body].motion = Motion::Released {
                from: Hold {
                    place: [x, -6.0],
                    turn: 0.0,
                },
                how,
                launch,
            };
        }
        step.is_stirred = true;
    });
    let states = scene.play(&gpu, 3.0);
    assert_eq!(place(&states[15][0]), [0.0, -6.0], "ждёт");
    assert!(states[15][2].speed()[0] > 15.0, "летит");
    assert_eq!(states[15][2].hold().turn, 0.0, "не вертится");
    let last = states.last().unwrap();
    assert!(place(&last[0])[1] > -1.0, "сбили: {:?}", last[0]);
    assert_eq!(place(&last[1]), [6.0, -6.0], "не тронули");
}

/// Удар никуда не пропадает: сколько один отдал, столько другой получил, сколько бы соседей у него ни было.
#[test]
fn a_hit_keeps_the_momentum() {
    let gpu = open();
    let mut scene = Scene::new();
    let square = scene.form(&boxes([1.0, 1.0]));
    let ball = scene.form(&Outline::Disc { radius: 0.5 });
    scene.weather.gravity = [0.0; 2];
    for (form, x, y) in [
        (ball, -4.0, -10.0),
        (square, 0.0, -10.0),
        (square, 1.01, -10.4),
        (square, 1.01, -9.35),
    ] {
        scene.put(form, [x, y], 0.0);
    }
    scene.bodies[0].1.weight = 3.0;
    scene.script = Box::new(|number, step| {
        let at = |number: usize| Hold {
            place: [-4.0 + number as f32 * 0.1, -10.0],
            turn: 0.0,
        };
        match number {
            0..5 => {
                step.moments[0].motion = Motion::Held {
                    from: at(number),
                    to: at(number + 1),
                }
            }
            5 => {
                step.moments[0].motion = Motion::Released {
                    from: at(5),
                    how: Release::KeepsPush,
                    launch: [0.0; 3],
                }
            }
            _ => {}
        }
    });
    let states = scene.play(&gpu, 2.0);
    let ball_mass = 3.0 * Form::new(&Outline::Disc { radius: 0.5 }).unwrap().area();
    let momentum = |step: &[State], axis: usize| {
        let boxes: f32 = step[1..].iter().map(|own| own.speed()[axis]).sum();
        step[0].speed()[axis] * ball_mass + boxes
    };
    let before = momentum(&states[8], 0);
    let after = momentum(states.last().unwrap(), 0);
    assert!((before - 6.0 * ball_mass).abs() < 0.05, "{before}");
    assert!(
        (after - before).abs() < before * 0.03,
        "{before} -> {after}"
    );
    assert!(momentum(states.last().unwrap(), 1).abs() < before * 0.03);
}

/// Спящего соседа будит удар.
#[test]
fn a_hit_wakes_the_neighbours() {
    let gpu = open();
    let mut scene = Scene::new();
    let square = scene.form(&boxes([1.0, 1.0]));
    let ball = scene.form(&Outline::Disc { radius: 0.5 });
    scene.put(square, [0.0, -0.5], 0.0);
    scene.put(square, [1.02, -0.5], 0.0);
    scene.put(ball, [-6.0, -0.5], 0.0);
    scene.bodies[2].1.weight = 5.0;
    scene.script = Box::new(|number, step| {
        let at = |number: usize| Hold {
            place: [-6.0 + number.saturating_sub(100) as f32 * 0.2, -0.5],
            turn: 0.0,
        };
        step.moments[2].motion = match number {
            0..120 => Motion::Held {
                from: at(number),
                to: at(number + 1),
            },
            120 => Motion::Released {
                from: at(120),
                how: Release::KeepsPush,
                launch: [0.0; 3],
            },
            _ => Motion::Free,
        };
    });
    let states = scene.play(&gpu, 4.0);
    assert_eq!(fastest(&states[99][..2]), 0.0, "уснули");
    let moved = [0, 1].map(|body| place(&states[239][body])[0] - scene.start[body].place[0]);
    assert!(moved[0] > 0.3 && moved[1] > 0.3, "{moved:?}");
}

#[test]
fn strangers_and_other_edges_are_not_noticed() {
    let gpu = open();
    let mut scene = Scene::new();
    let square = scene.form(&boxes([1.0, 1.0]));
    scene.put(square, [0.0, -0.5], 0.0);
    scene.put(square, [0.0, -3.0], 0.0);
    scene.put(square, [5.0, -3.0], 0.0);
    scene.strangers.push((0, 1));
    scene.bodies[2].1.edges = [false; 4];
    let states = scene.play(&gpu, 2.0);
    let last = states.last().unwrap();
    assert!(
        (place(&last[1])[1] + 0.5).abs() < 0.02,
        "прошёл сквозь соседа"
    );
    assert!(place(&last[2])[1] > 10.0, "улетел за нижний край");
}

/// Тела, которые с самого начала стоят одно в другом, друг друга не замечают и не выстреливают. А разошлись — снова
/// сталкиваются.
#[test]
fn overlapping_bodies_do_not_explode() {
    let gpu = open();
    let mut scene = Scene::new();
    let square = scene.form(&boxes([1.0, 1.0]));
    scene.put(square, [0.0, -0.5], 0.0);
    scene.put(square, [0.3, -0.5], 0.0);
    let states = scene.play(&gpu, 3.0);
    let speed = states.iter().map(|step| fastest(step)).fold(0.0, f32::max);
    assert!(speed < 6.0, "{speed}");
    let last = states.last().unwrap();
    let gap = place(&last[1])[0] - place(&last[0])[0];
    assert!((gap - 0.3).abs() < 0.05, "пропускают друг друга: {gap}");
}

#[test]
fn wind_and_forces_carry_bodies_away() {
    let gpu = open();
    let mut scene = Scene::new();
    let square = scene.form(&boxes([1.0, 1.0]));
    for x in [-10.0, 0.0, 10.0] {
        scene.put(square, [x, -10.0], 0.0);
    }
    scene.weather.gravity = [0.0; 2];
    scene.weather.wind = [6.0, 0.0];
    scene.weather.drag = 1.0;
    scene.bodies[1].1.windage = 0.0;
    scene.bodies[2].1.windage = 0.0;
    scene.weather.forces.push(Force {
        push: Push::Attract,
        place: [10.0, -14.0],
        radius: 6.0,
        strength: 20.0,
        turn: 0.0,
    });
    let states = scene.play(&gpu, 1.0);
    let last = states.last().unwrap();
    assert!(place(&last[0])[0] > -8.5, "ветер унёс: {:?}", last[0]);
    assert!((place(&last[1])[0]).abs() < 0.01, "ветра не слушается");
    assert!(place(&last[2])[1] < -11.0, "притянуло: {:?}", last[2]);
}

/// Считать дальше можно с любого шага, и ответ тот же до последнего знака. Оба способа — одной группой и проход за
/// проходом — считают одно и то же, но это разные программы, и последний знак у них может не совпасть.
#[test]
fn the_same_world_gives_the_same_numbers() {
    let gpu = open();
    let scene = |extra: usize| {
        let mut scene = Scene::new();
        let letter = scene.form(&letter_l());
        for number in 0..12 {
            let (column, row) = ((number % 4) as f32, (number / 4) as f32);
            scene.put(letter, [column * 1.1, -2.0 - row * 1.5], number as f32);
        }
        for _ in 0..extra {
            scene.put(letter, [0.0, 0.0], 0.0);
        }
        scene.script = Box::new(|_, step| {
            for moment in step.moments.iter_mut().skip(12) {
                moment.motion = Motion::Absent;
            }
        });
        scene
    };
    let own = scene(0);
    let whole = own.play(&gpu, 2.0);
    assert!(own.play(&gpu, 2.0) == whole, "повтор");
    let mut solver = own.solver(&gpu);
    let count = own.bodies.len();
    let reel = Reel::new(&gpu, count, 120, 0).unwrap();
    solver.run(&own.steps(0..45), &reel, 0).unwrap();
    let middle = solver.keep().unwrap();
    assert!(
        common::states_of(&gpu, &middle, count) == whole[44],
        "порцией"
    );
    solver.run(&own.steps(45..120), &reel, 45).unwrap();
    let records = common::records_of(&gpu, &reel, 120);
    for (record, states) in records.iter().zip(&whole) {
        for ([x, y, turn, _], state) in record.iter().zip(states) {
            let hold = state.hold();
            assert_eq!(([*x, *y], *turn), (hold.place, hold.turn), "лента");
        }
    }
    let picks = [(119, 3), (0, 0)].map(|(step, body)| Pick {
        reel: &reel,
        step,
        body,
    });
    let picked = pick(&gpu, &picks).unwrap();
    assert_eq!(picked, [records[119][3], records[0][0]], "названные тела");
    let beyond = Pick {
        reel: &reel,
        step: 120,
        body: 0,
    };
    assert!(pick(&gpu, &[beyond]).is_err());
    // Другой расчёт того же мира продолжает с чужого снимка.
    let mut other = own.solver(&gpu);
    other.rewind(Some(middle));
    let (rest, _) = common::played(&gpu, &mut other, count, &own.steps(45..120));
    assert!(rest == whole[45..], "с середины");
    other.rewind(None);
    let (again, _) = common::played(&gpu, &mut other, count, &own.steps(0..45));
    assert!(again == whole[..45], "с начала");
    let crowd = scene(300).play(&gpu, 2.0);
    // Пока буквы не разлетелись от ударов, мелкая разница ещё не выросла.
    for (one, other) in crowd[25].iter().zip(&whole[25]) {
        let [a, b] = [place(one), place(other)];
        assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-3, "{a:?} {b:?}");
    }
    assert!(scene(300).play(&gpu, 2.0) == crowd, "повтор проходов");
}

/// Процессор слышит те же удары, что записаны в состоянии тел, и объём рассказа от числа тел не зависит.
#[test]
fn the_processor_hears_the_strongest_hits() {
    /// Тише этого карта не рассказывает.
    const QUIET: f32 = 1.5;
    let gpu = open();
    for (count, is_crowd) in [(5, false), (64, false), (400, true)] {
        let mut scene = Scene::new();
        let square = scene.form(&boxes([1.0, 1.0]));
        for number in 0..count {
            // Все падают на пол в один шаг, но с разной скоростью.
            scene.put(square, [number as f32 * 2.0, -1.5], 0.0);
        }
        scene.script = Box::new(|_, step| {
            for (body, moment) in step.moments.iter_mut().enumerate() {
                if let Motion::Released { launch, .. } = &mut moment.motion {
                    *launch = [0.0, 3.0 + body as f32 * 0.02, 0.0];
                }
            }
        });
        let (states, news) = scene.play_and_listen(&gpu, 1.0);
        for (states, news) in states.iter().zip(&news) {
            assert!((fastest(states) - news.fastest).abs() < 1e-3);
            let spin = states.iter().map(|own| own.spin().abs());
            assert!((spin.fold(0.0, f32::max) - news.spin).abs() < 1e-3);
            let mut own: Vec<(usize, Hit)> = states
                .iter()
                .enumerate()
                .filter_map(|(body, state)| Some((body, state.hit()?)))
                .filter(|(_, hit)| hit.speed > QUIET)
                .collect();
            assert!(news.hits.len() <= 64, "объём не растёт");
            for heard in &news.hits {
                let hit = states[heard.body].hit().unwrap();
                assert_eq!((heard.speed, heard.place), (hit.speed, hit.place));
            }
            if !is_crowd {
                assert_eq!(own.len(), news.hits.len(), "слышно всё");
            }
            own.sort_by(|(_, one), (_, other)| other.speed.total_cmp(&one.speed));
            if let Some((_, loudest)) = own.first() {
                let heard = news.hits.iter().map(|hit| hit.speed);
                let heard = heard.fold(0.0, f32::max);
                assert!(loudest.speed - heard < 0.1, "самый сильный не потерян");
            }
        }
        let most = news.iter().map(|news| news.hits.len()).max().unwrap();
        assert!(most >= count.min(5), "{count}: {most}");
    }
}

#[test]
fn a_wrong_record_is_refused() {
    let gpu = open();
    let mut scene = Scene::new();
    let square = scene.form(&boxes([1.0, 1.0]));
    scene.put(square, [0.0, 0.0], 0.0);
    let mut solver = scene.solver(&gpu);
    let reel = Reel::new(&gpu, 1, 1, 0).unwrap();
    assert!(solver.run(&[], &reel, 0).is_err());
    assert!(
        solver.run(&scene.steps(0..1), &reel, 1).is_err(),
        "лента кончилась"
    );
    let foreign = Reel::new(&gpu, 2, 1, 0).unwrap();
    assert!(solver.run(&scene.steps(0..1), &foreign, 0).is_err());
    let mut steps = scene.steps(0..1);
    steps[0].moments.clear();
    assert!(solver.run(&steps, &reel, 0).is_err());
    let setup = Setup {
        forms: &scene.forms,
        bodies: &[Body::solid(7, 0, 0)],
        ..Default::default()
    };
    assert!(Solver::new(&Programs::build(&gpu).unwrap(), &setup).is_err());
}

/// Сколько стоят десять секунд физики. Запускать с `--release -- --ignored --nocapture`.
#[test]
#[ignore = "замер, а не проверка"]
fn ten_seconds_cost() {
    let gpu = Gpu::headless(Validation::Off).unwrap();
    for count in [10, 50, 200, 256, 257, 1000] {
        let mut scene = Scene::new();
        let letter = scene.form(&letter_l());
        for number in 0..count {
            let (column, row) = ((number % 20) as f32, (number / 20) as f32);
            scene.put(
                letter,
                [column * 1.2 - 12.0, -2.0 - row * 1.4],
                number as f32,
            );
        }
        let started = std::time::Instant::now();
        let mut solver = scene.solver(&gpu);
        eprintln!("{count} букв: сборка {:?}", started.elapsed());
        let steps = scene.steps(0..10 * STEPS_PER_SECOND as usize);
        let started = std::time::Instant::now();
        let news = common::passed(&gpu, &mut solver, count, &steps);
        eprintln!(
            "{count} букв: {:?}, в конце скорость {}",
            started.elapsed(),
            news.last().unwrap().fastest
        );
    }
}

/// Силуэт высотой три, правый край которого уходит за кадр на `pace`.
fn silhouettes(scene: &mut Scene, count: usize, left: f32, pace: f32) -> Vec<usize> {
    let mut forms = Vec::new();
    for frame in 0..count {
        let x = left + frame as f32 * pace;
        let ring = vec![[left, -3.0], [x + 1.0, -3.0], [x + 1.0, 0.5], [left, 0.5]];
        scene.forms.push(Form::of_silhouette(&[ring]).unwrap());
        forms.push(scene.forms.len() - 1);
    }
    forms
}

/// Кадров силуэта вдвое меньше, чем шагов: на каждый приходится по два.
fn between(forms: &[usize], step: usize) -> Option<Living> {
    let frame = (step / 2).min(forms.len() - 1);
    let next = (frame + 1).min(forms.len() - 1);
    let half = (step % 2) as f32 / 2.0;
    Some(Living {
        between: [forms[frame], forms[next]],
        parts: [half, half + 0.5],
    })
}

/// Силуэт сам места не меняет, меняется только его форма: край всё равно толкает то, на что наступает, и отдаёт
/// свою скорость, а то, что лежит сверху, держит.
#[test]
fn a_changing_silhouette_pushes_and_holds() {
    const SECONDS: f32 = 1.0;
    // Кадр силуэта — два шага: край идёт со скоростью три единицы в секунду.
    let pace = 3.0 * 2.0 * DT;
    let gpu = open();
    let mut scene = Scene::new();
    let forms = silhouettes(&mut scene, 40, -6.0, pace);
    let crate_form = scene.form(&boxes([0.8, 0.8]));
    let hand = scene.put(forms[0], [0.0, 0.0], 0.0);
    let ahead = scene.put(crate_form, [-4.0, -0.4], 0.0);
    let above = scene.put(crate_form, [-5.5, -3.4], 0.0);
    scene.script = Box::new(move |number, step| {
        let still = Hold::default();
        step.moments[hand].motion = Motion::Held {
            from: still,
            to: still,
        };
        step.moments[hand].living = between(&forms, number);
    });
    let states = scene.play(&gpu, SECONDS);
    let last = states.last().unwrap();
    let edge = -5.0 + 3.0 * SECONDS;
    let left = last[ahead].hold().place[0] - 0.4;
    assert!(left > edge - 0.1, "край на {edge}, ящик на {left}");
    let fastest = states.iter().map(|now| now[ahead].speed()[0]);
    let fastest = fastest.fold(0.0, f32::max);
    assert!((2.6..4.5).contains(&fastest), "{fastest}");
    let low = last[above].hold().place[1];
    assert!((-3.6..-3.2).contains(&low), "верхний ящик на {low}");
    let first = states.iter().position(|now| now[ahead].hit().is_some());
    assert!(first.is_some(), "удар силуэта не замечен");
}

#[test]
fn a_silhouette_without_forms_is_refused() {
    let gpu = open();
    let mut scene = Scene::new();
    let form = scene.form(&boxes([1.0, 1.0]));
    let body = scene.put(form, [0.0, -2.0], 0.0);
    scene.script = Box::new(move |_, step| {
        step.moments[body].living = Some(Living {
            between: [0, 7],
            parts: [0.0, 1.0],
        });
    });
    let steps = scene.steps(0..1);
    let reel = Reel::new(&gpu, 1, 1, 0).unwrap();
    assert!(scene.solver(&gpu).run(&steps, &reel, 0).is_err());
}
