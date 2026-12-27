//! Путь по кадру: форма отдельно от скорости, и никаких движений, о которых не просили.
use super::*;
use crate::model::clip_style::ClipStyle;
use crate::model::keyframe::{ClipKeyframes, Easing, EasingPreset, Keyframe, StyleParameter};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn v(x: f32, y: f32) -> MaskVector {
    MaskVector::new(x, y)
}

/// Плавный путь через `places`, по ключу в секунду.
fn path(places: &[(f32, f32)]) -> MotionPath {
    let mut path = MotionPath::default();
    for (second, (x, y)) in places.iter().enumerate() {
        path.upsert(secs(second as f64), v(*x, *y), Bend::Smooth)
            .unwrap();
    }
    path
}

fn at(path: &MotionPath, seconds: f64) -> MaskVector {
    path.track().evaluate(secs(seconds)).unwrap().place()
}

fn assert_same(before: &MotionPath, after: &MotionPath, shift: f64, until: f64) {
    for step in 0..=60 {
        let moment = until * f64::from(step) / 60.0;
        let (was, now) = (at(before, moment + shift), at(after, moment));
        assert!(was.minus(now).length() < 0.3, "{moment}: {was:?} {now:?}");
    }
}

#[test]
fn two_keys_make_a_straight_even_line() {
    let line = path(&[(0.0, 0.0), (100.0, 40.0)]);
    assert_eq!(at(&line, 0.25), v(25.0, 10.0));
    assert_eq!(at(&line, 0.5), v(50.0, 20.0));
}

/// «Бумеранг» After Effects и Premiere: два одинаковых ключа, а предмет уезжает и возвращается.
#[test]
fn waiting_between_equal_keys_is_really_waiting() {
    let still = path(&[(0.0, 0.0), (300.0, 80.0), (300.0, 80.0), (0.0, 400.0)]);
    for step in 0..=20 {
        assert_eq!(at(&still, 1.0 + f64::from(step) / 20.0), v(300.0, 80.0));
    }
}

/// На развороте плавная точка не вылетает дальше своего места.
#[test]
fn a_turn_back_does_not_overshoot() {
    let there_and_back = path(&[(0.0, 0.0), (200.0, 0.0), (50.0, 0.0)]);
    for step in 0..=200 {
        let place = at(&there_and_back, f64::from(step) / 100.0);
        assert!(
            (-0.01..=200.01).contains(&place.x) && place.y.abs() < 0.01,
            "{place:?}"
        );
    }
}

#[test]
fn a_middle_key_is_passed_smoothly_and_exactly() {
    let arc = path(&[(0.0, 0.0), (100.0, 100.0), (200.0, 0.0)]);
    assert!(
        arc.track()
            .key_at(secs(1.0))
            .unwrap()
            .value
            .is_near(v(100.0, 100.0))
    );
    // Слева и справа от точки клип идёт в одну сторону: угла нет.
    let (before, after) = (at(&arc, 0.99), at(&arc, 1.01));
    assert!((before.y - after.y).abs() < 0.05 && after.x - before.x > 1.0);
    // Дуга выпуклая: на полпути она выше прямой.
    assert!(at(&arc, 0.5).y > 52.0, "{:?}", at(&arc, 0.5));

    let mut corner = arc;
    corner.bend_at(secs(1.0), Bend::Corner).unwrap();
    let (before, after) = (at(&corner, 0.99), at(&corner, 1.01));
    assert!(
        (before.y - after.y).abs() < 0.05,
        "оба на подходе к одной точке"
    );
    assert!(
        100.0 - before.y > 0.9,
        "к углу клип подходит с полного хода"
    );
}

/// Согнули линию — скорость осталась ровной: проходится доля длины, а не доля кривой.
#[test]
fn bending_the_line_does_not_change_the_speed() {
    let mut bent = path(&[(0.0, 0.0), (400.0, 0.0)]);
    let tip = v(0.0, 300.0);
    bent.pull(secs(0.0), Whisker::Leaving, tip, OtherWhisker::Follows)
        .unwrap();
    let steps: Vec<f32> = (0..40)
        .map(|step| {
            let moment = |step: i32| f64::from(step) / 40.0;
            at(&bent, moment(step + 1))
                .minus(at(&bent, moment(step)))
                .length()
        })
        .collect();
    let (least, most) = steps
        .iter()
        .fold((f32::MAX, 0.0_f32), |(least, most), step| {
            (least.min(*step), most.max(*step))
        });
    assert!(most / least < 1.05, "{least} … {most}");
}

#[test]
fn easing_that_overshoots_goes_on_along_the_line() {
    let mut line = path(&[(0.0, 0.0), (100.0, 0.0)]);
    let handle = |time, value| super::super::CurveHandle::new(time, value).unwrap();
    let easing = Easing::Curve(super::super::Curve {
        start: handle(0.3, 0.0),
        finish: handle(0.4, 1.8),
    });
    line.edit(TrackEdit::Ease {
        at: secs(0.0),
        easing,
    })
    .unwrap();
    let farthest = (0..=100)
        .map(|step| at(&line, f64::from(step) / 100.0).x)
        .fold(0.0, f32::max);
    assert!(farthest > 105.0, "{farthest}");
    let mut bent = line;
    bent.pull(
        secs(1.0),
        Whisker::Arriving,
        v(-60.0, -60.0),
        OtherWhisker::Stays,
    )
    .unwrap();
    let past = (0..=100).map(|step| at(&bent, f64::from(step) / 100.0));
    // За концом путь продолжается туда, куда смотрел ус.
    assert!(
        past.into_iter()
            .any(|place| place.x > 103.0 && place.y > 3.0)
    );
}

/// Ключ, поставленный на линию, не меняет ни формы, ни скорости — даже посреди плавного хода.
#[test]
fn a_key_on_the_line_changes_nothing() {
    let mut arc = path(&[(0.0, 0.0), (300.0, 250.0), (500.0, -100.0)]);
    let easing = EasingPreset::SmoothBoth.easing();
    arc.edit(TrackEdit::Ease {
        at: secs(0.0),
        easing,
    })
    .unwrap();
    for moment in [0.35, 1.6] {
        let mut marked = arc.clone();
        marked.mark(secs(moment), Bend::Smooth).unwrap();
        assert_eq!(marked.track().keys().len(), 4);
        assert_same(&arc, &marked, 0.0, 2.0);
    }
    // На прямой ручные усы не появляются.
    let mut line = path(&[(0.0, 0.0), (100.0, 0.0)]);
    line.mark(secs(0.5), Bend::Smooth).unwrap();
    assert!(
        line.track()
            .keys()
            .iter()
            .all(|key| key.value.bend() == Bend::Smooth)
    );
}

#[test]
fn a_cut_path_goes_the_same_way_in_both_halves() {
    let arc = path(&[(0.0, 0.0), (300.0, 250.0), (500.0, -100.0), (0.0, -300.0)]);
    let keys = ClipKeyframes::new(Default::default(), arc.clone());
    for cut in [0.4, 1.0, 1.7] {
        let first = keys.window(Time::ZERO, secs(cut));
        let second = keys.window(secs(cut), secs(3.0));
        assert_same(&arc, first.path(), 0.0, cut);
        assert_same(&arc, second.path(), cut, 3.0 - cut);
        // Сдвиг всей половины на ноль проходит через пересчёт усов: форма и после него прежняя.
        let mut edited = second.clone();
        let last = secs(3.0 - cut);
        let end = edited.path().track().key_at(last).unwrap().value.place();
        edited.path_mut().upsert(last, end, Bend::Smooth).unwrap();
        assert_same(&arc, edited.path(), cut, 3.0 - cut);
    }
}

#[test]
fn whiskers_turn_together_until_they_are_parted() {
    let mut arc = path(&[(0.0, 0.0), (100.0, 0.0), (200.0, 0.0)]);
    let (middle, tip) = (secs(1.0), v(0.0, 50.0));
    let opposite = |path: &MotionPath| {
        let key = path.track().key_at(secs(1.0)).unwrap();
        key.value.whisker(Whisker::Arriving)
    };
    let length = opposite(&arc).length();
    arc.pull(middle, Whisker::Leaving, tip, OtherWhisker::Follows)
        .unwrap();
    assert!(opposite(&arc).minus(v(0.0, -length)).length() < 0.01);
    arc.pull(middle, Whisker::Leaving, v(40.0, 0.0), OtherWhisker::Stays)
        .unwrap();
    assert!(opposite(&arc).minus(v(0.0, -length)).length() < 0.01);
    // Разведённые усы сами обратно не складываются.
    arc.pull(
        middle,
        Whisker::Leaving,
        v(0.0, 40.0),
        OtherWhisker::Follows,
    )
    .unwrap();
    assert!(opposite(&arc).minus(v(0.0, -length)).length() < 0.01);
}

#[test]
fn an_even_path_keeps_its_shape_and_its_ends() {
    let mut uneven = path(&[(0.0, 0.0), (300.0, 0.0), (400.0, 0.0), (400.0, 0.0)]);
    uneven.even_out();
    let times: Vec<f64> = uneven
        .track()
        .keys()
        .iter()
        .map(|key| key.at.as_secs_f64())
        .collect();
    assert!((times[1] - 2.25).abs() < 1e-3, "{times:?}");
    assert_eq!((times[0], times[3]), (0.0, 3.0));
    assert!(times.windows(2).all(|pair| pair[0] < pair[1]));
}

fn animated(path: MotionPath) -> ClipKeyframes {
    ClipKeyframes::new(Default::default(), path)
}

/// Разведённые и снова собранные оси ведут клип там же, где он шёл.
#[test]
fn separating_and_joining_the_axes_keeps_the_motion() {
    let mut bent = path(&[(0.0, 0.0), (300.0, 250.0), (500.0, -100.0)]);
    let easing = EasingPreset::SmoothBoth.easing();
    bent.edit(TrackEdit::Ease {
        at: secs(1.0),
        easing,
    })
    .unwrap();
    let mut straight = path(&[(0.0, 0.0), (300.0, 250.0)]);
    straight
        .edit(TrackEdit::Ease {
            at: secs(0.0),
            easing,
        })
        .unwrap();
    for (path, most_keys) in [(bent, 12), (straight, 2)] {
        let whole = animated(path);
        let mut apart = whole.clone();
        apart.separate_axes();
        assert!(!apart.path().is_animated() && apart.drives(StyleParameter::PositionX));
        for axis in [StyleParameter::PositionX, StyleParameter::PositionY] {
            let keys = apart.track(axis).unwrap().keys().len();
            assert!(keys <= most_keys, "{axis:?}: {keys}");
        }
        let mut joined = apart.clone();
        joined.join_axes(&ClipStyle::default());
        assert!(joined.path().is_animated() && joined.track(StyleParameter::PositionY).is_none());
        let keys = joined.path().track().keys().len();
        assert!(keys <= most_keys * 2, "вместе: {keys}");
        for step in 0..=120 {
            let moment = secs(f64::from(step) / 60.0);
            let place = |keys: &ClipKeyframes| {
                let style = keys.evaluate_style(&ClipStyle::default(), moment);
                v(style.pos_x, style.pos_y)
            };
            let was = place(&whole);
            for (keys, name) in [(&apart, "врозь"), (&joined, "вместе")] {
                let off = place(keys).minus(was).length();
                assert!(off < 0.6, "{name}, {moment:?}: {off}");
            }
        }
    }
}

/// Одна ось с ключами, другая стоит: при сборке стоящая берётся из вида клипа.
#[test]
fn joining_remembers_the_axis_that_stood_still() {
    let mut keys = ClipKeyframes::default();
    for (second, value) in [(0.0, 10.0), (1.0, 90.0)] {
        let numbers = keys.numbers_mut();
        numbers
            .upsert(StyleParameter::PositionX, secs(second), value)
            .unwrap();
    }
    let still = ClipStyle {
        pos_y: 70.0,
        ..ClipStyle::default()
    };
    keys.join_axes(&still);
    assert_eq!(at(keys.path(), 0.5), v(50.0, 70.0));
}

#[test]
fn a_broken_path_is_refused_whole() {
    let mut arc = path(&[(0.0, 0.0), (100.0, 0.0)]);
    let before = arc.clone();
    let missing = secs(0.5);
    assert_eq!(
        arc.bend_at(missing, Bend::Corner),
        Err(KeyframeError::KeyNotFound)
    );
    let nowhere = v(f32::NAN, 0.0);
    let pulled = arc.pull(secs(0.0), Whisker::Leaving, nowhere, OtherWhisker::Stays);
    assert_eq!(pulled, Err(KeyframeError::NotFiniteValue));
    assert_eq!(
        arc.upsert(missing, nowhere, Bend::Smooth),
        Err(KeyframeError::NotFiniteValue)
    );
    assert_eq!(arc, before);
    let repeated = [0.0, 0.0].map(|at| Keyframe {
        at: secs(at),
        value: PathPoint::default(),
        easing: Easing::default(),
    });
    assert!(KeyframeTrack::from_keys(repeated.to_vec()).is_err());
}
