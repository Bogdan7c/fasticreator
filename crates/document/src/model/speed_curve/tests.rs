use super::*;
use crate::model::keyframe::{Curve, CurveHandle};
use crate::model::project::ClipMotion;
use crate::model::time::TimeSpan;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn times(value: f32) -> Speed {
    Speed::from_multiplier(value).unwrap()
}

/// Точка с переходом по `reach` секунд материала в каждую сторону.
fn point(at: f64, speed: f32, reach: f64) -> SpeedPoint {
    SpeedPoint {
        at: secs(at),
        speed: times(speed),
        ramp: SpeedRamp {
            before: secs(reach),
            after: secs(reach),
            easing: EasingPreset::SmoothBoth.easing(),
        },
    }
}

fn curve(first: f32, points: &[SpeedPoint]) -> SpeedCurve {
    SpeedCurve::new(times(first), points.to_vec()).unwrap()
}

fn near(actual: Time, expected: f64) {
    let gap = actual.as_secs_f64() - expected;
    assert!(
        gap.abs() < 1e-6,
        "{} вместо {expected}",
        actual.as_secs_f64()
    );
}

#[test]
fn abrupt_sections_go_at_their_own_speed() {
    let curve = curve(1.0, &[point(2.0, 0.5, 0.0), point(3.0, 4.0, 0.0)]);
    near(curve.length_between(Time::ZERO, secs(7.0)), 2.0 + 2.0 + 1.0);
    near(curve.advance(Time::ZERO, secs(3.0)), 2.5);
    near(curve.advance(secs(2.5), secs(1.5)), 5.0);
    near(curve.advance(secs(5.0), secs(-1.5)), 2.5);
    // За краями материала крайние участки продолжаются.
    near(curve.advance(secs(1.0), secs(-3.0)), -2.0);
    let sections = [0.0, 1.9, 2.0, 2.9, 3.0, 90.0].map(|at| curve.section_at(secs(at)));
    assert_eq!(sections, [0, 0, 1, 1, 2, 2]);
}

/// Куда бы ни пошли по кривой, обратная дорога приводит туда же, а половины складываются в целое.
#[test]
fn the_way_there_and_back_is_the_same_and_pieces_add_up() {
    let curve = curve(
        1.0,
        &[
            point(2.0, 0.1, 0.8),
            point(3.0, 8.0, 0.9),
            point(9.0, 1.0, 2.0),
        ],
    );
    let whole = curve.length_between(Time::ZERO, secs(12.0));
    for step in 0..240 {
        let source = secs(f64::from(step) / 20.0);
        let before = curve.length_between(Time::ZERO, source);
        let back = curve.advance(Time::ZERO, before);
        // Меньше звукового отсчёта: на самом быстром участке тик монтажа — восемь тиков файла.
        assert!((back.ticks() - source.ticks()).abs() <= 16, "{step}");
        assert!(back <= source, "клип не выходит за свой материал");
        let after = curve.length_between(source, secs(12.0));
        assert!((before.ticks() + after.ticks() - whole.ticks()).abs() <= 2);
    }
}

#[test]
fn a_ramp_is_smooth_and_its_shape_is_editable() {
    let smooth = curve(1.0, &[point(2.0, 3.0, 1.0)]);
    assert_eq!(smooth.ramp_span(0), Some((secs(1.0), secs(3.0))));
    let mut last = 1.0;
    for step in 0..400 {
        let speed = smooth.speed_at(secs(f64::from(step) / 100.0));
        assert!(
            speed >= last && speed - last < 0.06,
            "{step}: {last} → {speed}"
        );
        last = speed;
    }
    assert!(
        (smooth.speed_at(secs(2.0)) - 2.0).abs() < 0.05,
        "посередине — среднее"
    );

    // Кривая, которая держится у первой скорости почти до конца, проходит материал дольше.
    let late = Easing::Curve(Curve {
        start: CurveHandle::new(0.9, 0.0).unwrap(),
        finish: CurveHandle::new(1.0, 0.5).unwrap(),
    });
    let ramp = SpeedRamp {
        easing: late,
        ..smooth.points()[0].ramp
    };
    let held = smooth.with_ramp(0, ramp);
    let length = |curve: &SpeedCurve| curve.length_between(Time::ZERO, secs(4.0));
    assert!(length(&held).ticks() > length(&smooth).ticks() + secs(0.1).ticks());
}

/// Тесно стоящим точкам переходы достаются поровну с их желаниями, а записанное не портится.
#[test]
fn crowded_ramps_share_the_room_and_get_it_back() {
    let crowded = curve(1.0, &[point(2.0, 3.0, 1.0), point(3.0, 1.0, 1.0)]);
    assert_eq!(crowded.ramp_span(0), Some((secs(1.0), secs(2.5))));
    assert_eq!(crowded.ramp_span(1), Some((secs(2.5), secs(4.0))));
    let apart = crowded.with_point_at(1, secs(6.0), Time::ZERO);
    assert_eq!(apart.ramp_span(0), Some((secs(1.0), secs(3.0))));
    let first = curve(1.0, &[point(0.5, 3.0, 2.0)]);
    assert_eq!(first.ramp_span(0), Some((Time::ZERO, secs(2.5))));
}

#[test]
fn a_new_point_changes_nothing_until_it_is_used() {
    let before = curve(1.0, &[point(4.0, 0.5, 0.0)]);
    let after = before.with_point(secs(6.0)).unwrap();
    assert_eq!(after.points().len(), 2);
    for step in 0..100 {
        let at = secs(f64::from(step) / 10.0);
        let (old, new) = (
            before.advance(Time::ZERO, at),
            after.advance(Time::ZERO, at),
        );
        assert!((old.ticks() - new.ticks()).abs() <= 1);
    }
    assert_eq!(after.with_point(secs(6.0)), None, "место занято");
    assert_eq!(after.without_point(1), before);
    assert_eq!(after.without_point(7), after);
}

#[test]
fn a_moved_point_never_jumps_over_its_neighbours() {
    let curve = curve(1.0, &[point(2.0, 2.0, 0.0), point(4.0, 1.0, 0.0)]);
    let place = |moved: SpeedCurve, index: usize| moved.points()[index].at;
    let gap = secs(0.5);
    assert_eq!(place(curve.with_point_at(0, secs(9.0), gap), 0), secs(3.5));
    assert_eq!(place(curve.with_point_at(1, secs(0.0), gap), 1), secs(2.5));
    assert_eq!(
        place(curve.with_point_at(0, secs(-3.0), gap), 0),
        Time::ZERO
    );
}

#[test]
fn acceleration_keeps_the_shape_within_the_allowed_speeds() {
    let curve = curve(1.0, &[point(2.0, 4.0, 0.5)]);
    assert_eq!(curve.accelerated(2.0).extremes(), (2.0, 8.0));
    assert_eq!(curve.accelerated(100.0).extremes(), (2.5, 10.0));
    let slow = curve.accelerated(0.001).extremes();
    assert!((slow.0 - 0.1).abs() < 1e-6 && (slow.1 - 0.4).abs() < 1e-6);
}

#[test]
fn broken_points_are_refused() {
    let good = point(2.0, 2.0, 0.5);
    let bad = |points: Vec<SpeedPoint>| SpeedCurve::new(Speed::NORMAL, points).is_err();
    assert!(bad(vec![good, good]), "две точки в одном месте");
    assert!(bad(vec![point(-1.0, 2.0, 0.5)]));
    assert!(bad(vec![point(1.0, 2.0, -0.5)]));
    let many = (0..=MAX_POINTS).map(|at| point(at as f64, 2.0, 0.0));
    assert!(bad(many.collect()));
    // Порядок в файле не важен.
    let sorted = SpeedCurve::new(Speed::NORMAL, vec![point(3.0, 1.0, 0.0), good]).unwrap();
    assert_eq!(sorted.points()[0], good);
}

#[test]
fn presets_fit_the_clip_and_follow_the_viewer() {
    let material = TimeSpan::new(secs(10.0), secs(20.0));
    for preset in SpeedPreset::ALL {
        let forward = preset.curve(material, ClipMotion::Forward, Focus::Middle);
        let backward = preset.curve(material, ClipMotion::Reverse, Focus::Middle);
        for point in forward.points() {
            assert!(point.at > material.start() && point.at < material.end());
        }
        let length = |curve: &SpeedCurve| {
            curve
                .length_between(material.start(), material.end())
                .as_secs_f64()
        };
        // Назад зритель видит ту же историю: клип длится столько же.
        assert!(
            (length(&forward) - length(&backward)).abs() < 0.01,
            "{preset:?}"
        );
        let seen = |curve: &SpeedCurve, share: f64| curve.speed_at(secs(10.0 + 10.0 * share));
        for share in [0.02, 0.5, 0.98] {
            let gap = seen(&forward, share) - seen(&backward, 1.0 - share);
            assert!(gap.abs() < 0.05, "{preset:?} на {share}");
        }
    }
    let ramp = SpeedPreset::SpeedRamp.curve(material, ClipMotion::Forward, Focus::At(0.3));
    assert!((ramp.speed_at(secs(13.0)) - 0.4).abs() < 1e-6);
    assert!(ramp.speed_at(secs(10.1)) > 3.9 && ramp.speed_at(secs(19.0)) > 3.9);
}

/// У стоп-кадра и у обрезка в пару тактов точкам негде разойтись.
#[test]
fn a_preset_without_room_for_its_points_leaves_the_speed_alone() {
    let start = secs(10.0);
    for ticks in [0, 1, 3] {
        let material = TimeSpan::new(start, Time::from_ticks(start.ticks() + ticks));
        for preset in SpeedPreset::ALL {
            let curve = preset.curve(material, ClipMotion::Forward, Focus::Middle);
            let same = SpeedCurve::new(curve.first(), curve.points().to_vec());
            assert_eq!(same, Ok(curve), "{preset:?} на {ticks} тактах");
        }
    }
}
