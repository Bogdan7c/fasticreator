//! Дым и огонь от документа до кадра.
#![allow(clippy::unwrap_used)]
use super::{
    matter_tests::{save, seen},
    stage_of,
    tests::{Stage, choice, range, seconds},
};
use crate::model::{
    ids::ClipId,
    physics::{MatterKind, PhysicsKnob as Knob, PhysicsRole},
    project::ClipSpec,
    shape::{Shape, ShapeKind},
};
use crate::test_support::DirectEdits;
use media_engine::test_support::Pixels;
use property::KnobValue;

impl Stage {
    fn gas(&mut self, kind: MatterKind, place: [f32; 2], start: f64) -> ClipId {
        let frame = self.project.settings().frame_size();
        self.put(ClipSpec::matter(kind, frame, range(start, 8.0)), place)
    }

    /// Отпечаток дыма клипа в этот момент.
    fn haze(&self, clip: ClipId, at: f64) -> u64 {
        let whole = stage_of(&self.plan().bodies().unwrap()).unwrap();
        whole.smoke_at(clip, seconds(at)).unwrap().print
    }
}

/// Средняя яркость прямоугольника вокруг точки кадра.
fn bright(pixels: &Pixels, middle: [f64; 2], half: [f64; 2]) -> f64 {
    const TAPS: i32 = 12;
    let taps = (-TAPS..=TAPS).flat_map(|y| (-TAPS..=TAPS).map(move |x| [x, y]));
    let part = |tap: i32| f64::from(tap) / f64::from(TAPS);
    let taps: Vec<f64> = taps
        .map(|[x, y]| {
            let at = [middle[0] + half[0] * part(x), middle[1] + half[1] * part(y)];
            seen(pixels, at).into_iter().map(f64::from).sum::<f64>() / 3.0
        })
        .collect();
    taps.iter().sum::<f64>() / taps.len() as f64
}

/// Дым поднимается от источника, в первом кадре клипа он уже есть, а без разгона его там нет.
#[test]
fn smoke_rises_and_is_already_there_in_the_first_frame() {
    let above = |warm: f32, at: f64| {
        let mut stage = Stage::new();
        let smoke = stage.gas(MatterKind::Smoke, [0.0, 360.0], 1.0);
        stage.set(smoke, Knob::WarmUp, warm.into());
        assert_eq!(bright(&stage.shoot(0.9), [0.0, 0.0], [900.0, 500.0]), 0.0);
        bright(&stage.shoot(at), [0.0, 200.0], [150.0, 100.0])
    };
    assert_eq!(above(0.0, 1.0), 0.0);
    assert!(above(2.0, 1.0) > 8.0);
    assert!(above(0.0, 3.0) > 8.0);
}

/// Вода сбивает огонь, а тот, кому она не страшна, горит дальше.
#[test]
fn water_puts_out_fire() {
    let warmth = |is_watered: bool, is_quenched: bool| {
        let mut stage = Stage::new();
        let fire = stage.gas(MatterKind::Fire, [0.0, 360.0], 0.0);
        stage.set(fire, Knob::Quenched, KnobValue::Flag(is_quenched));
        if is_watered {
            let stream = stage.gas(MatterKind::Water, [0.0, -400.0], 1.0);
            // Шире огня: по краям узкой струи он горел бы дальше.
            stage.set(stream, Knob::JetWidth, 560.0.into());
        }
        let pixels = stage.shoot(3.0);
        let taps = (-20..=20).flat_map(|x| (-20..=20).map(move |y| [x, y]));
        let warm = taps.map(|[x, y]| {
            let place = [f64::from(x) * 12.0, 200.0 + f64::from(y) * 12.0];
            let [red, _, blue] = seen(&pixels, place);
            f64::from(red.saturating_sub(blue))
        });
        warm.sum::<f64>() / 1681.0
    };
    let burning = warmth(false, true);
    assert!(burning > 20.0, "{burning}");
    let watered = warmth(true, true);
    assert!(watered < burning * 0.1, "{watered} из {burning}");
    let kept = warmth(true, false);
    assert!(kept > burning * 0.3, "{kept} из {burning}");
}

/// Полка останавливает дым и огонь, а кого дым не замечает, сквозь того проходит.
#[test]
fn an_obstacle_stops_smoke_and_an_exception_does_not() {
    let above = |kind: MatterKind, is_met: bool| {
        let mut stage = Stage::new();
        let shelf = stage.square(PhysicsRole::Obstacle, [0.0, 100.0]);
        stage.restyle(shelf, |style| {
            style.set_uniform_scale(false);
            style.set_scale_axes(1400.0, 10.0);
        });
        let gas = stage.gas(kind, [0.0, 360.0], 0.0);
        if !is_met {
            stage.set(gas, Knob::Meets, choice("except"));
            stage.project.toggle_physics_name(gas, shelf).unwrap();
        }
        bright(&stage.shoot(3.0), [0.0, 0.0], [400.0, 60.0])
    };
    for kind in [MatterKind::Smoke, MatterKind::Fire] {
        assert!(above(kind, true) < 0.5, "{kind:?} прошёл сквозь полку");
        assert!(above(kind, false) > 3.0, "{kind:?} не дошёл до верха");
    }
}

/// Фигура разом превращается в дым на своём месте, а потом он рассеивается. Дым от фигуры идёт, пока клип не кончится.
#[test]
fn an_object_turns_into_smoke_once_or_keeps_smoking() {
    let shots = |goes_on: &str| {
        let mut stage = Stage::new();
        let star = ClipSpec::shape(Shape::new(ShapeKind::Star), range(0.0, 1.0));
        let star = stage.put(star, [0.0, 100.0]);
        let smoke = stage.gas(MatterKind::Smoke, [700.0, 0.0], 1.0);
        stage.set(smoke, Knob::ComesFrom, choice("object"));
        stage.set(smoke, Knob::GoesOn, choice(goes_on));
        stage.set(smoke, Knob::Lasts, 0.5.into());
        stage.project.set_matter_object(smoke, Some(star)).unwrap();
        [1.0, 5.0].map(|at| bright(&stage.shoot(at), [0.0, 100.0], [60.0, 60.0]))
    };
    let [first, last] = shots("once");
    assert!(first > 60.0, "в первом кадре фигуры из дыма нет: {first}");
    assert!(last < 2.0, "разовый дым не рассеялся: {last}");
    let [first, last] = shots("always");
    assert!(first > 40.0 && last > 40.0, "{first} {last}");
}

/// Горящий предмет падает, и огонь летит вместе с ним, а не остаётся там, где его отпустили.
#[test]
fn fire_rides_the_falling_object() {
    let mut stage = Stage::new();
    let block = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let fire = stage.gas(MatterKind::Fire, [0.0, 0.0], 0.0);
    stage.set(fire, Knob::ComesFrom, choice("object"));
    stage.project.set_matter_object(fire, Some(block)).unwrap();
    let frame = stage.shoot(4.0);
    let [start, now] = [-300.0, 400.0].map(|y| bright(&frame, [0.0, y], [120.0, 60.0]));
    assert!(
        now > 25.0 && start < now / 4.0,
        "на старте {start}, на полу {now}"
    );
}

/// Каждая ручка меняет кадр, а краски и густота не заставляют считать заново.
#[test]
fn every_gas_knob_reaches_the_frame() {
    let scene = |kind: MatterKind, from: &str, change: Option<(Knob, KnobValue)>| {
        let mut stage = Stage::new();
        let star = ClipSpec::shape(Shape::new(ShapeKind::Star), range(0.0, 8.0));
        let star = stage.put(star, [500.0, 300.0]);
        let own = stage.gas(kind, [0.0, 300.0], 0.0);
        stage.set(own, Knob::ComesFrom, choice(from));
        // Мелкой сетки и короткого разгона хватает, чтобы разница была видна, а программный Vulkan успевает.
        stage.set(own, Knob::Detail, 48.0.into());
        stage.set(own, Knob::WarmUp, 0.5.into());
        stage.project.set_matter_object(own, Some(star)).unwrap();
        if let Some((knob, value)) = change {
            stage.set(own, knob, value);
        }
        let pixels = stage.shoot(0.6);
        let taps = (-26..26).flat_map(|y| (-47..47).map(move |x| [x, y]));
        let taps = taps.map(|tap| seen(&pixels, tap.map(|side: i32| f64::from(side) * 20.0)));
        (taps.collect::<Vec<_>>(), stage.haze(own, 0.6))
    };
    let number = |value: f32| KnobValue::Number(value);
    let red = KnobValue::Color([1.0, 0.0, 0.0, 1.0]);
    let both = [
        (Knob::GasFlow, number(30.0), false),
        (Knob::GasFlow, number(200.0), false),
        (Knob::Swirls, number(0.0), false),
        (Knob::Lasts, number(0.3), false),
        (Knob::JetWidth, number(500.0), false),
        (Knob::JetSpeed, number(900.0), false),
        (Knob::Aim, number(-20.0), false),
        (Knob::WarmUp, number(0.2), false),
        (Knob::Pattern, number(7.0), false),
        (Knob::Detail, number(96.0), false),
        (Knob::Tint, red.clone(), true),
        (Knob::Veil, number(20.0), true),
        (Knob::Relief, number(0.0), true),
    ];
    let own = [
        (MatterKind::Smoke, vec![(Knob::Rise, number(-100.0), false)]),
        (
            MatterKind::Fire,
            vec![
                (Knob::FlameHeight, number(250.0), false),
                (Knob::Fumes, number(0.0), false),
                (Knob::Glow, number(20.0), true),
                (Knob::FumeTint, red, true),
            ],
        ),
    ];
    for (kind, special) in own {
        let usual = scene(kind, "stream", None);
        for (knob, value, is_look) in both.iter().cloned().chain(special) {
            let changed = scene(kind, "stream", Some((knob, value)));
            assert!(changed.0 != usual.0, "{kind:?} {knob:?} ничего не меняет");
            assert_eq!(changed.1 == usual.1, is_look, "{kind:?} {knob:?}: расчёт");
        }
        let boxed = scene(kind, "box", None);
        for (knob, value) in [
            (Knob::BoxSides, KnobValue::Vector2([100.0, 300.0])),
            (Knob::GoesOn, choice("once")),
        ] {
            let changed = scene(kind, "box", Some((knob, value)));
            assert!(changed.0 != boxed.0, "{kind:?} {knob:?} ничего не меняет");
        }
        assert!(scene(kind, "object", None).0 != boxed.0);
    }
}

/// Кадры крупно: `MATTER_FRAMES=папка cargo test --bin fasticreator -- gas_scenes --ignored`
#[test]
#[ignore = "рисует картинки, а не проверяет"]
fn gas_scenes() {
    let folder = std::path::PathBuf::from(std::env::var("MATTER_FRAMES").unwrap());
    for kind in [MatterKind::Water, MatterKind::Sand] {
        let mut stage = Stage::new();
        stage.gas(MatterKind::Fire, [0.0, 380.0], 0.0);
        let stream = stage.gas(kind, [0.0, -400.0], 1.0);
        stage.set(stream, Knob::JetWidth, 260.0.into());
        for at in [140, 160, 180, 220, 300, 500] {
            let name = format!("quench-{}-{at}.ppm", kind.label());
            save(&folder.join(name), &stage.shoot(f64::from(at) / 100.0));
        }
    }
    for kind in [MatterKind::Smoke, MatterKind::Fire] {
        let mut stage = Stage::new();
        stage.gas(kind, [0.0, 380.0], 0.0);
        for at in [0, 200, 500] {
            let name = format!("gas-{}-{at}.ppm", kind.label());
            save(&folder.join(name), &stage.shoot(f64::from(at) / 100.0));
        }
        let mut stage = Stage::new();
        let ground = stage.square(PhysicsRole::Obstacle, [0.0, 0.0]);
        stage.restyle(ground, |style| style.set_scale_axes(250.0, 250.0));
        let title = stage.title("SMOKE", [-500.0, 200.0]);
        stage.restyle(title, |style| style.set_scale_axes(300.0, 300.0));
        stage.set(title, Knob::Acts, choice("obstacle"));
        let around = stage.gas(kind, [0.0, 0.0], 0.0);
        stage.set(around, Knob::ComesFrom, choice("object"));
        stage
            .project
            .set_matter_object(around, Some(title))
            .unwrap();
        stage.gas(kind, [100.0, 420.0], 0.0);
        for at in [0, 200, 500] {
            let name = format!("gas-scene-{}-{at}.ppm", kind.label());
            save(&folder.join(name), &stage.shoot(f64::from(at) / 100.0));
        }
    }
}
