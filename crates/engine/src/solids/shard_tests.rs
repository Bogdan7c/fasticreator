//! Бьющееся от документа до кадра: падает целым, разлетается от удара и повторяется.
#![allow(clippy::unwrap_used)]
use super::{
    picture_tests::{VIEW, is_lit},
    stage_of,
    tests::{Stage, choice, range, seconds},
};
use crate::model::{
    ids::ClipId,
    physics::{ForceKind, Physics, PhysicsKnob as Knob, PhysicsRole, Strike},
    project::ClipSpec,
    shape::{Shape, ShapeKind},
};
use media_engine::{
    test_support::{Pixels, gpu},
    timeline::Posture,
};
use property::KnobValue;

/// Половина стороны квадрата, который кладёт [`Stage::square`].
const HALF: f64 = 50.0;

impl Stage {
    /// Прямоугольник такой ширины и высоты.
    fn pane(&mut self, place: [f32; 2], [width, height]: [f32; 2]) -> ClipId {
        let pane = self.square(PhysicsRole::Brittle, place);
        self.restyle(pane, |style| {
            style.set_uniform_scale(false);
            style.set_scale_axes(width, height);
        });
        pane
    }

    fn posture(&self, clip: ClipId, at: f64) -> Posture {
        let whole = stage_of(&self.plan().bodies().unwrap()).unwrap();
        whole.posture_at(clip, seconds(at), None).unwrap().posture
    }

    /// Рамка того, что осталось: левый, верхний, правый и нижний край в точках кадра.
    fn frame_of(&self, clip: ClipId, at: f64) -> [f32; 4] {
        let glance = media_engine::render::Glance::build(&gpu()).unwrap();
        let rings = glance.rings(&gpu(), &self.posture(clip, at)).unwrap();
        let corners = rings.iter().flatten();
        corners.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |all, [x, y]| {
            [
                all[0].min(*x),
                all[1].min(*y),
                all[2].max(*x),
                all[3].max(*y),
            ]
        })
    }
}

/// Сколько точек кадра светлые в этом прямоугольнике от его середины, в долях.
fn filled(pixels: &Pixels, [left, top, right, bottom]: [f64; 4]) -> f64 {
    const SIDE: u32 = 60;
    let place = |number: u32, from: f64, to: f64| {
        from + (to - from) * (f64::from(number) + 0.5) / f64::from(SIDE)
    };
    let all = (0..SIDE * SIDE).filter(|number| {
        let at = [
            place(number % SIDE, left, right),
            place(number / SIDE, top, bottom),
        ];
        is_lit(pixels, at)
    });
    all.count() as f64 / f64::from(SIDE * SIDE)
}

/// Пластина падает целой, у пола разлетается, и на кадре остаётся столько же картинки, сколько было.
#[test]
fn a_falling_pane_shatters_on_the_frame() {
    let mut stage = Stage::new();
    let pane = stage.pane([0.0, -100.0], [400.0, 200.0]);
    stage.set(pane, Knob::CrackEdges, 0.0.into());
    let [half_width, half_height] = [HALF * 4.0, HALF * 2.0];
    let still = stage.shoot(0.0);
    let own = [
        -half_width,
        -100.0 - half_height,
        half_width,
        -100.0 + half_height,
    ];
    assert!(filled(&still, own) > 0.99);
    // В полёте она ещё цела: рамка тех же размеров.
    let [left, top, right, bottom] = stage.frame_of(pane, 0.4);
    assert!((right - left - 400.0).abs() < 1.0 && (bottom - top - 200.0).abs() < 1.0);
    assert!(top > -190.0, "падает: {top}");
    let bodies = stage.plan().bodies().unwrap();
    let strikes = bodies.strikes_of(pane, range(0.0, 5.0));
    // Первым ударяется целое, а осколки звенят каждый сам, но пылят все вместе не в полсотни раз сильнее.
    assert_eq!(strikes[0].share, 1.0);
    let shards = &strikes[1..];
    assert!(shards.len() > 20 && shards.iter().all(|strike| strike.share == 0.02));
    let effect: f32 = shards.iter().map(Strike::effect).sum();
    let plain: f32 = shards.iter().map(|strike| strike.force).sum();
    assert!(effect < plain / 5.0, "{effect} из {plain}");
    // Осколки лежат внизу шире, чем была пластина, и ничего не пропало.
    let after = stage.shoot(5.5);
    assert_eq!(filled(&after, own), 0.0);
    let [left, top, right, bottom] = stage.frame_of(pane, 5.5);
    assert!(right - left > 420.0, "{left} {right}");
    assert!(
        (530.0..=542.0).contains(&bottom) && top > 150.0,
        "{top} {bottom}"
    );
    let seen = filled(&after, [-960.0, -540.0, 960.0, 540.0]);
    let before = filled(&still, [-960.0, -540.0, 960.0, 540.0]);
    assert!(
        seen > before * 0.75 && seen < before * 1.1,
        "{seen} из {before}"
    );
}

/// Ручки доходят до расчёта: крепкая пластина цела, немного откалывается — остаётся большой кусок, другой вариант и вид —
/// другие осколки.
#[test]
fn the_knobs_change_how_it_breaks() {
    let mut stage = Stage::new();
    let pane = stage.pane([0.0, -100.0], [400.0, 200.0]);
    let usual = stage.shoot(1.6);
    let mut shot = |knob: Knob, value: KnobValue| {
        let before = stage.project.clone();
        stage.set(pane, knob, value);
        let pixels = stage.shoot(1.6);
        let frame = stage.frame_of(pane, 5.0);
        stage.project = before;
        (pixels, frame)
    };
    let differs = |pixels: &Pixels| {
        let places = (0..VIEW.width * VIEW.height).step_by(7);
        let at = |number: u32| {
            let place = |at: u32, side: u32| (f64::from(at) + 0.5) / f64::from(side);
            [
                place(number % VIEW.width, VIEW.width),
                place(number / VIEW.width, VIEW.height),
            ]
        };
        places
            .map(at)
            .any(|[x, y]| pixels.at(x, y) != usual.at(x, y))
    };
    let (_, [left, top, right, bottom]) = shot(Knob::Toughness, 5000.0.into());
    assert!((right - left - 400.0).abs() < 2.0 && (bottom - top - 200.0).abs() < 2.0);
    for (knob, value) in [
        (Knob::Variant, 7.0.into()),
        (Knob::LooksLike, choice("stone")),
        (Knob::LooksLike, choice("wood")),
        (Knob::Shards, 6.0.into()),
        (Knob::BreaksOff, 15.0.into()),
        (Knob::Burst, 150.0.into()),
        (Knob::CrackEdges, 0.0.into()),
    ] {
        assert!(differs(&shot(knob, value.clone()).0), "{knob:?} {value:?}");
    }
}

/// Окно в раме само не падает, а брошенный в него шар пробивает дыру и вылетает с другой стороны.
#[test]
fn a_window_in_its_frame_is_punched_through() {
    let mut stage = Stage::new();
    let pane = stage.pane([0.0, 0.0], [40.0, 600.0]);
    stage.set(pane, Knob::Stays, KnobValue::Flag(true));
    stage.set(pane, Knob::BreaksOff, 20.0.into());
    let ball = Shape::new(ShapeKind::Ellipse);
    let ball =
        ClipSpec::shape(ball, range(0.0, 6.0)).with_physics(Physics::new(PhysicsRole::Solid));
    let ball = stage.put(ball, [-600.0, 0.0]);
    stage.restyle(ball, |style| style.set_scale_axes(20.0, 20.0));
    stage.set(ball, Knob::Throw, KnobValue::Vector2([1400.0, 0.0]));
    let no_weight = stage.put(
        ClipSpec::force(ForceKind::Gravity, range(0.0, 6.0)),
        [0.0; 2],
    );
    stage.set(no_weight, Knob::Strength, 0.0.into());
    let [left, top, right, bottom] = stage.frame_of(pane, 0.2);
    assert_eq!(
        [left, top, right, bottom].map(f32::round),
        [-20.0, -300.0, 20.0, 300.0]
    );
    let after = stage.shoot(1.5);
    // Верх и низ окна на месте, а посередине дыра.
    assert!(filled(&after, [-18.0, -290.0, 18.0, -230.0]) > 0.95);
    assert!(filled(&after, [-18.0, 230.0, 18.0, 290.0]) > 0.95);
    assert!(filled(&after, [-18.0, -20.0, 18.0, 20.0]) < 0.6);
    assert!(
        stage.look(ball, 1.5).0.x > 100.0,
        "{:?}",
        stage.look(ball, 1.5)
    );
}

/// Обычный мяч, упавший на окно с трети кадра, его разбивает без единой правки ручек; мяч полегче пуха — отскакивает.
#[test]
fn a_dropped_ball_breaks_a_window_by_default() {
    for (weight, breaks) in [(None, true), (Some(0.1), false)] {
        let mut stage = Stage::new();
        let pane = stage.pane([0.0, 280.0], [480.0, 270.0]);
        stage.set(pane, Knob::Stays, KnobValue::Flag(true));
        let ball = ClipSpec::shape(Shape::new(ShapeKind::Ellipse), range(0.0, 6.0));
        let ball = ball.with_physics(Physics::new(PhysicsRole::Solid));
        let ball = stage.put(ball, [50.0, -300.0]);
        stage.restyle(ball, |style| style.set_scale_axes(30.0, 30.0));
        if let Some(weight) = weight {
            stage.set(ball, Knob::Weight, weight.into());
        }
        let [left, top, right, bottom] = stage.frame_of(pane, 3.0);
        let is_whole = (right - left - 480.0).abs() < 1.0 && (bottom - top - 270.0).abs() < 1.0;
        assert_eq!(
            !is_whole, breaks,
            "вес {weight:?}: {left} {top} {right} {bottom}"
        );
    }
}

/// Кадры крупно: смотреть глазами. `LIMP_FRAMES=папка cargo test … shard_frames -- --ignored`
#[test]
#[ignore = "рисует картинки, а не проверяет"]
fn shard_frames() {
    let folder = std::path::PathBuf::from(std::env::var("LIMP_FRAMES").unwrap());
    let save = |name: String, pixels: &Pixels| {
        let mut bytes = format!("P6 {} {} 255\n", VIEW.width, VIEW.height).into_bytes();
        for y in 0..VIEW.height {
            for x in 0..VIEW.width {
                let place = |at: u32, side: u32| (f64::from(at) + 0.5) / f64::from(side);
                bytes.extend(pixels.at(place(x, VIEW.width), place(y, VIEW.height)));
            }
        }
        std::fs::write(folder.join(name), bytes).unwrap();
    };
    for (number, kind) in ["glass", "stone", "wood"].into_iter().enumerate() {
        let mut stage = Stage::new();
        let x = -550.0;
        let pane = stage.pane([x, -150.0], [500.0, 320.0]);
        stage.set(pane, Knob::LooksLike, choice(kind));
        let star = ClipSpec::shape(Shape::new(ShapeKind::Star), range(0.0, 6.0));
        let star = star.with_physics(Physics::new(PhysicsRole::Brittle));
        let star = stage.put(star, [50.0, -100.0]);
        stage.set(star, Knob::LooksLike, choice(kind));
        let title = stage.title("BREAK", [600.0, -150.0]);
        stage.set(title, Knob::Acts, choice("brittle"));
        stage.set(title, Knob::LooksLike, choice(kind));
        stage.restyle(title, |style| style.set_scale_axes(180.0, 180.0));
        for at in [80, 95, 110, 140, 400] {
            save(
                format!("shards-{number}-{kind}-{at}.ppm"),
                &stage.shoot(f64::from(at) / 100.0),
            );
        }
    }
}
