use super::*;
use crate::model::{
    keyframe::{Bend, EasingPreset, MotionPath, PathPoint, Spring},
    mask::MaskVector,
};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Все виды хода: ровный, кривая, пружина и скачок; концы прохода разные.
fn track(way: RepeatWay) -> KeyframeTrack {
    let keys = [
        (0.5, 10.0, EasingPreset::SmoothStart.easing()),
        (1.0, 40.0, Easing::Spring(Spring::USUAL)),
        (1.7, 20.0, Easing::Hold),
        (2.0, 30.0, EasingPreset::Linear.easing()),
        (2.5, 90.0, Easing::default()),
    ];
    let keys = keys.map(|(at, value, easing)| Keyframe {
        at: secs(at),
        value,
        easing,
    });
    let mut track = KeyframeTrack::from_keys(keys.to_vec()).unwrap();
    track.set_repeat(Some(Repeat::whole(way)));
    track
}

fn value(track: &KeyframeTrack, at: f64) -> f32 {
    track.evaluate(secs(at)).unwrap()
}

#[test]
fn the_pass_starts_again_or_goes_back() {
    let again = track(RepeatWay::Again);
    let back = track(RepeatWay::BackAndForth);
    for step in 1..40 {
        let passed = f64::from(step) * 0.05;
        let first = value(&again, 0.5 + passed);
        assert!((value(&again, 2.5 + passed) - first).abs() < 1e-3);
        assert!((value(&again, 6.5 + passed) - first).abs() < 1e-3);
        assert!(
            (value(&back, 4.5 - passed + 2.0 * passed) - value(&back, 0.5 + passed)).abs() < 1e-3
        );
        // Обратный проход — зеркало первого.
        assert!(
            (value(&back, 4.5 - passed) - first).abs() < 1e-3,
            "{passed}"
        );
    }
    assert_eq!(value(&again, 0.0), 10.0, "до первого ключа ход стоит");
    assert_eq!(value(&again, 2.5), 90.0, "последний ключ виден");
}

/// Разрез не меняет ни одного кадра, сколько бы проходов ни осталось за ним.
#[test]
fn a_cut_piece_shows_the_same_as_the_whole() {
    for way in RepeatWay::ALL {
        let whole = track(way);
        for (start, end) in [
            (0.0, 12.0),
            (1.2, 12.0),
            (3.1, 12.0),
            (5.3, 7.9),
            (9.0, 12.0),
        ] {
            let piece = whole.window(secs(start), secs(end));
            for step in 0..200 {
                let at = start + (end - start) * f64::from(step) / 200.0 + 0.0013;
                let (own, cut) = (value(&whole, at), value(&piece, at - start));
                assert!(
                    (own - cut).abs() < 0.05,
                    "{way:?} {start}..{end} at {at}: {own} {cut}"
                );
            }
            let is_long = end - start > 5.0;
            assert_eq!(piece.cycle().is_some(), is_long, "{way:?} {start}..{end}");
        }
        // Клип короче прохода: повторять уже нечего.
        assert_eq!(whole.window(secs(0.0), secs(1.5)).repeat(), None);
    }
}

/// Правка ключа видна во всех проходах, а один оставшийся ключ просто стоит.
#[test]
fn the_repeat_is_alive() {
    let mut track = track(RepeatWay::Again);
    track.upsert(secs(1.0), 77.0).unwrap();
    assert_eq!(value(&track, 3.0), 77.0);
    for at in [1.0, 1.7, 2.0, 2.5] {
        track.remove(secs(at)).unwrap();
    }
    assert_eq!(value(&track, 9.0), 10.0);
    track.remove(secs(0.5)).unwrap();
    assert_eq!(track.repeat(), None, "пустая дорожка о повторе забывает");
}

#[test]
fn echoes_stand_where_the_keys_are_shown_again() {
    let cycle = track(RepeatWay::BackAndForth).cycle().unwrap();
    let found: Vec<f64> = cycle
        .echoes(secs(1.0), secs(7.0))
        .map(|at| (at.as_secs_f64() * 10.0).round() / 10.0)
        .collect();
    assert_eq!(found, [4.0, 5.0]);
}

/// Изогнутый путь идёт назад по той же линии, и разрез её не ломает.
#[test]
fn a_bent_path_goes_back_along_itself() {
    let point = |at: f64, x: f32, y: f32| Keyframe {
        at: secs(at),
        value: PathPoint::new(MaskVector::new(x, y), Bend::Smooth),
        easing: EasingPreset::SmoothBoth.easing(),
    };
    let keys = vec![
        point(0.0, 0.0, 0.0),
        point(1.0, 300.0, 200.0),
        point(2.0, 600.0, 0.0),
    ];
    for way in RepeatWay::ALL {
        let mut track = KeyframeTrack::from_keys(keys.clone()).unwrap();
        track.set_repeat(Some(Repeat::whole(way)));
        let whole = MotionPath::new(track);
        let piece = whole.window(secs(2.6), secs(9.0));
        for step in 0..120 {
            let at = 2.6 + f64::from(step) * 0.05 + 0.0013;
            let place = |path: &MotionPath, at: f64| {
                let point: PathPoint = path.track().evaluate(secs(at)).unwrap();
                point.place()
            };
            let far = place(&whole, at).minus(place(&piece, at - 2.6)).length();
            assert!(far < 1.0, "{way:?} at {at}: {far}");
        }
    }
}
