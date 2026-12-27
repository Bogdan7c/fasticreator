//! Рябь от эффекта на клипе до самого кадра.
#![allow(clippy::unwrap_used)]
use super::{
    hit_tests::timeline,
    matter_tests::{save, seen},
    stage_of,
    tests::{Stage, choice, range, seconds},
};
use crate::engine::to_media_time;
use crate::model::{
    creative::{EffectKind, RippleKnob as Knob},
    ids::{ClipId, EffectId},
    physics::PhysicsRole,
    project::{ClipSpec, MediaPlace, NewTrackPlace},
    shape::{Shape, ShapeKind, ShapeKnob},
};
use crate::test_support::DirectEdits;
use effect_catalog::{Settings, built_in};
use media_engine::test_support::Pixels;
use property::{Id, KnobValue};
use std::sync::Arc;

fn rippling(changes: &[(&str, KnobValue)]) -> EffectKind {
    let effect = built_in::effect(Id::new("ripples").unwrap()).unwrap();
    let kind = EffectKind::Catalog(Settings::new(Arc::clone(effect)));
    changes.iter().fold(kind, |kind, (knob, value)| {
        kind.with_value(Id::new(knob).unwrap(), value).unwrap()
    })
}

impl Stage {
    /// Серая плита шириной во весь кадр: на ней видны блики и тени волн.
    fn pool(&mut self, length: f64) -> ClipId {
        let mut plate = Shape::new(ShapeKind::Rectangle);
        for (side, long) in ShapeKnob::SIZE.into_iter().zip([2100.0, 1300.0]) {
            plate.set_constant(side.id(), &KnobValue::Number(long));
        }
        self.put(ClipSpec::shape(plate, range(0.0, length)), [0.0; 2])
    }

    fn ripple(&mut self, clip: ClipId, changes: &[(&str, KnobValue)]) -> EffectId {
        let kind = rippling(changes);
        self.project.add_clip_effect(clip, kind).unwrap()
    }

    /// Отпечаток воды эффекта в этот момент.
    fn swell(&self, owner: (ClipId, EffectId), at: f64) -> u64 {
        let whole = stage_of(&self.plan().bodies().unwrap()).unwrap();
        whole.waves_at(owner, seconds(at)).unwrap().print
    }
}

fn tapped(pixels: &Pixels, middle: [f64; 2], half: [f64; 2]) -> Vec<f64> {
    const TAPS: i32 = 20;
    let part = |tap: i32| f64::from(tap) / f64::from(TAPS);
    let taps = (-TAPS..=TAPS).flat_map(|y| (-TAPS..=TAPS).map(move |x| [x, y]));
    taps.map(|[x, y]| {
        let at = [middle[0] + half[0] * part(x), middle[1] + half[1] * part(y)];
        seen(pixels, at).into_iter().map(f64::from).sum::<f64>() / 3.0
    })
    .collect()
}

/// Насколько неровно закрашен прямоугольник: гладкая вода плиту не меняет.
fn uneven(pixels: &Pixels, middle: [f64; 2], half: [f64; 2]) -> f64 {
    let taps = tapped(pixels, middle, half);
    let mean = taps.iter().sum::<f64>() / taps.len() as f64;
    (taps.iter().map(|tap| (tap - mean).powi(2)).sum::<f64>() / taps.len() as f64).sqrt()
}

const WHOLE: ([f64; 2], [f64; 2]) = ([0.0; 2], [900.0, 500.0]);

/// Дождь рябит с первого же кадра, а без разгона первый кадр гладкий.
#[test]
fn rain_ripples_from_the_first_frame() {
    let shades = |warm: f32| {
        let mut stage = Stage::new();
        let pool = stage.pool(4.0);
        stage.ripple(pool, &[("warm_up", warm.into())]);
        [0.0, 2.0].map(|at| uneven(&stage.shoot(at), WHOLE.0, WHOLE.1))
    };
    let [first, later] = shades(1.5);
    assert!(first > 0.3 && later > 0.3, "{first} {later}");
    let [still, later] = shades(0.0);
    assert!(still < 0.1 && later > 0.3, "{still} {later}");
}

/// Капель падает в точку клипа, и вместе с клипом она уезжает.
#[test]
fn a_drip_falls_where_the_clip_has_it() {
    let mut stage = Stage::new();
    let pool = stage.pool(4.0);
    stage.ripple(
        pool,
        &[
            ("falls", choice("drip")),
            ("place", KnobValue::Vector2([-500.0, 0.0])),
            ("often", 2.0.into()),
            ("lasts", 0.3.into()),
        ],
    );
    let sides = |stage: &Stage| {
        let frame = stage.shoot(2.0);
        [-500.0, 500.0].map(|x| uneven(&frame, [x, 0.0], [200.0, 200.0]))
    };
    let [left, right] = sides(&stage);
    assert!(left > 1.0 && right < left / 5.0, "{left} {right}");
    // Плита, перевёрнутая вверх ногами, закрывает тот же кадр, а точка капели уходит на другую сторону.
    stage.restyle(pool, |style| style.rotation = 180.0);
    let [left, right] = sides(&stage);
    assert!(right > 1.0 && left < right / 5.0, "{left} {right}");
}

/// Предмет, который падает в кадре, оставляет на соседнем клипе след, а без «Wake» — нет. Слой эффектов рябит так же, как клип.
#[test]
fn a_falling_object_leaves_a_wake_on_the_picture() {
    let shade = |wake: f32, on_layer: bool| {
        let mut stage = Stage::new();
        let pool = stage.pool(4.0);
        let knobs = [("falls", choice("none")), ("wake", wake.into())];
        if on_layer {
            let top = stage.project.tracks()[0].id();
            let place = MediaPlace::NewTrack(NewTrackPlace::Above(top));
            let kind = rippling(&knobs);
            let layer = stage
                .project
                .insert_effect_layer(kind, range(0.0, 4.0), place);
            layer.unwrap();
        } else {
            stage.ripple(pool, &knobs);
        }
        stage.square(PhysicsRole::Solid, [0.0, -400.0]);
        // Слева от предмета: сам он туда не заходит.
        uneven(&stage.shoot(0.9), [-200.0, -200.0], [120.0, 200.0])
    };
    for on_layer in [false, true] {
        let (calm, wake) = (shade(0.0, on_layer), shade(100.0, on_layer));
        assert!(calm < 0.05, "слой {on_layer}: {calm}");
        assert!(wake > 0.2, "слой {on_layer}: {wake}");
    }
}

/// Разрез клипа рябь не сбивает: вторая половина идёт с того же места.
#[test]
fn a_cut_does_not_restart_the_rain() {
    let frame = |is_cut: bool| {
        let mut stage = Stage::new();
        let pool = stage.pool(6.0);
        stage.ripple(pool, &[("lasts", 0.4.into())]);
        if is_cut {
            stage.project.split_clip(pool, seconds(3.0)).unwrap();
        }
        tapped(&stage.shoot(3.1), WHOLE.0, WHOLE.1)
    };
    let (whole, cut) = (frame(false), frame(true));
    let pairs = whole.iter().zip(&cut);
    let apart = pairs.map(|(one, other)| (one - other).abs());
    let apart = apart.fold(0.0, f64::max);
    assert!(apart <= 3.0, "после разреза рябь другая: {apart}");
}

/// Перебрать эффекты кадра можно, не дожидаясь воды: этим занят и поток интерфейса.
#[test]
fn asking_for_effects_does_not_wait_for_the_water() {
    let mut stage = Stage::new();
    let pool = stage.pool(60.0);
    stage.ripple(pool, &[("detail", 540.0.into())]);
    let plan = stage.plan();
    let montage = timeline(&plan);
    let clip = &montage.visual_tracks[0].clips[0];
    let late = to_media_time(seconds(59.0));
    assert_eq!(clip.effects.at(late).len(), 1);
    let readiness = plan.bodies().unwrap().unhurried().readiness();
    assert!(readiness.is_none_or(|own| own.ready < seconds(59.0)));
}

/// Каждая ручка меняет кадр, а вид ряби воду заново считать не заставляет.
#[test]
fn every_ripple_knob_reaches_the_frame() {
    let scene = |falls: &str, change: Option<(&'static str, KnobValue)>| {
        let mut stage = Stage::new();
        let pool = stage.pool(4.0);
        let mut knobs = vec![
            ("falls", choice(falls)),
            ("detail", 90.0.into()),
            ("often", 8.0.into()),
        ];
        knobs.extend(change);
        let effect = stage.ripple(pool, &knobs);
        // Плита и сама стоит на пути у волн, и едет сквозь них.
        let boat = stage.square(PhysicsRole::Obstacle, [300.0, 0.0]);
        stage.restyle(boat, |style| style.set_scale_axes(300.0, 300.0));
        stage.square(PhysicsRole::Solid, [-300.0, -300.0]);
        let shown = tapped(&stage.shoot(0.8), WHOLE.0, WHOLE.1);
        (shown, stage.swell((pool, effect), 0.8))
    };
    let number = |value: f32| KnobValue::Number(value);
    let rain = [
        ("often", number(1.0), false),
        ("size", number(100.0), false),
        ("speed", number(30.0), false),
        ("lasts", number(0.1), false),
        ("wake", number(0.0), false),
        ("banks", KnobValue::Flag(false), false),
        ("edges", KnobValue::Flag(true), false),
        ("rings", number(1.0), false),
        ("uneven", number(0.0), false),
        ("warm_up", number(0.0), false),
        ("detail", number(150.0), false),
        ("pattern", number(9.0), false),
        ("shine", number(0.0), true),
        ("mix", number(20.0), true),
    ];
    let usual = scene("rain", None);
    for (knob, value, is_look) in rain {
        let changed = scene("rain", Some((knob, value)));
        assert!(changed.0 != usual.0, "{knob} ничего не меняет");
        assert_eq!(changed.1 == usual.1, is_look, "{knob}: расчёт");
    }
    let drip = scene("drip", None);
    assert!(drip.0 != usual.0 && scene("none", None).0 != usual.0);
    let moved = KnobValue::Vector2([200.0, 100.0]);
    assert!(scene("drip", Some(("place", moved))).0 != drip.0);
    // На ровной плите сдвигать нечего: «Strength» проверяет тест рендера.
    let strong = scene("rain", Some(("strength", number(300.0))));
    assert_eq!(strong.1, usual.1);
}

/// Имена ручек в коде и в описании эффекта одни и те же.
#[test]
fn every_knob_name_is_known_to_the_effect() {
    let kind = rippling(&[]);
    for knob in [
        Knob::Place,
        Knob::Often,
        Knob::Size,
        Knob::Strength,
        Knob::Speed,
        Knob::Lasts,
        Knob::Wake,
        Knob::Banks,
        Knob::Edges,
        Knob::Shine,
        Knob::Rings,
        Knob::Uneven,
        Knob::WarmUp,
        Knob::Detail,
        Knob::Pattern,
        Knob::Mix,
    ] {
        let id = knob.id().unwrap();
        let settings = kind.settings().unwrap();
        assert!(settings.effect().knob(id).is_some(), "{knob:?}");
    }
}

/// Кадры крупно: `MATTER_FRAMES=папка cargo test --bin fasticreator -- wave_scenes --ignored`
#[test]
#[ignore = "рисует картинки, а не проверяет"]
fn wave_scenes() {
    let folder = std::path::PathBuf::from(std::env::var("MATTER_FRAMES").unwrap());
    let shoot = |name: &str, stage: &Stage| {
        for at in [0, 80, 200] {
            let file = folder.join(format!("wave-{name}-{at}.ppm"));
            save(&file, &stage.shoot(f64::from(at) / 100.0));
        }
    };
    for (name, falls) in [("rain", "rain"), ("drip", "drip"), ("wake", "none")] {
        let mut stage = Stage::new();
        let island = stage.square(PhysicsRole::Obstacle, [450.0, 0.0]);
        stage.restyle(island, |style| style.set_scale_axes(200.0, 200.0));
        stage.square(PhysicsRole::Solid, [-450.0, -500.0]);
        for row in 0..5_u8 {
            let y = -400.0 + f32::from(row) * 200.0;
            let title = ClipSpec::text("T", "RIPPLES ON THE WATER", range(0.0, 6.0));
            let title = stage.put(title, [0.0, y]);
            stage.restyle(title, |style| style.set_scale_axes(200.0, 200.0));
        }
        stage.pool(6.0);
        let top = stage.project.tracks()[0].id();
        let place = MediaPlace::NewTrack(NewTrackPlace::Above(top));
        let kind = rippling(&[("falls", choice(falls)), ("often", 2.0.into())]);
        let layer = stage
            .project
            .insert_effect_layer(kind, range(0.0, 6.0), place);
        layer.unwrap();
        shoot(name, &stage);
    }
}
