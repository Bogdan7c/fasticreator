use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    copies::ZoneKnob,
    keyframe::Bend,
    lead::{KnobAddress, LeadScale, LeadWay},
    project::{ClipSpec, TrackKind},
    time::TimeRange,
};

const SCALE: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Scale);
const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);
const CALM: HandCare = HandCare {
    smoothing: Time::ZERO,
    looseness: 0.004,
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Титр со второй секунды по двенадцатую.
fn scene() -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "title");
    let range = TimeRange::new(seconds(2.0), seconds(12.0)).unwrap();
    let title = ClipSpec::text("title", "title", range);
    let clip = project.add_clip(track, title).unwrap();
    (project, clip)
}

/// Дубль с секунды `from` по `to` от начала клипа, шестьдесят образцов в секунду.
fn take(
    parameter: KeyframeParameter,
    [from, to]: [f64; 2],
    hand: impl Fn(f64) -> KnobValue,
) -> KnobTake {
    let count = ((to - from) * 60.0) as usize;
    let moments = (0..=count).map(|index| from + index as f64 / 60.0);
    KnobTake {
        parameter,
        samples: moments.map(|at| (seconds(at), hand(at))).collect(),
    }
}

fn number(project: &Project, clip: ClipId, knob: KeyframeParameter, local: f64) -> f32 {
    let clip = project.clip(clip).unwrap();
    let value = clip.parameter_at(knob, seconds(local + 2.0)).unwrap();
    value.number().unwrap()
}

fn keys(project: &Project, clip: ClipId, knob: KeyframeParameter) -> Vec<f64> {
    let track = project.clip(clip).unwrap().keyframe_track(knob);
    let track = track.map(|track| track.keys().to_vec()).unwrap_or_default();
    track.iter().map(|key| key.at.as_secs_f64()).collect()
}

/// Круг рукой за четыре секунды: горсть ключей, и клип идёт за рукой.
#[test]
fn a_hand_drawn_circle_becomes_a_few_points() {
    let (mut project, clip) = scene();
    let place = |at: f64| {
        let turn = (at / 4.0 * std::f64::consts::TAU) as f32;
        // Рука дрожит на два пикселя.
        let shiver = (at * 97.0).sin() as f32 * 2.0;
        MaskVector::new(300.0 * turn.cos() + shiver, 300.0 * turn.sin() - shiver)
    };
    let hand = take(KeyframeParameter::Position, [1.0, 5.0], |at| {
        place(at - 1.0).into()
    });
    let care = HandCare {
        smoothing: seconds(0.1),
        ..CALM
    };
    project.record_clip_knobs(clip, &[hand], care).unwrap();
    let count = keys(&project, clip, KeyframeParameter::Position).len();
    assert!((3..=12).contains(&count), "{count}");
    for step in 0..=80 {
        let at = f64::from(step) / 20.0;
        let clip = project.clip(clip).unwrap();
        let shown = clip.parameter_at(KeyframeParameter::Position, seconds(at + 3.0));
        let shown = shown.unwrap();
        let [x, y] = shown.vector().unwrap() else {
            unreachable!()
        };
        let far = MaskVector::new(*x, *y).minus(place(at)).length();
        assert!(far < 15.0, "{at}: {far}");
    }
}

/// Перезаписан только отрезок дубля: ключи до и после него стоят где стояли.
#[test]
fn a_take_replaces_only_its_own_time() {
    let (mut project, clip) = scene();
    for (at, value) in [(0.0, 100.0), (3.0, 50.0), (4.0, 80.0), (9.0, 200.0)] {
        project
            .set_clip_keyframe(clip, SCALE, seconds(at), value)
            .unwrap();
    }
    let hand = take(SCALE, [2.0, 6.0], |at| (120.0 + at as f32 * 5.0).into());
    project.record_clip_knobs(clip, &[hand], CALM).unwrap();
    assert_eq!(keys(&project, clip, SCALE), [0.0, 2.0, 6.0, 9.0]);
    assert!((number(&project, clip, SCALE, 4.0) - 140.0).abs() < 1.0);
    assert_eq!(number(&project, clip, SCALE, 0.0), 100.0);
    assert_eq!(number(&project, clip, SCALE, 9.0), 200.0);
}

/// Ручку подержали на месте. Без ключей это просто новое значение, а между ключами — остановка.
#[test]
fn a_still_hand_holds_the_knob() {
    let (mut project, clip) = scene();
    let still = take(OPACITY, [1.0, 3.0], |_| 40.0.into());
    project.record_clip_knobs(clip, &[still], CALM).unwrap();
    assert!(keys(&project, clip, OPACITY).is_empty());
    assert_eq!(number(&project, clip, OPACITY, 9.0), 40.0);

    for (at, value) in [(0.0, 100.0), (8.0, 0.0)] {
        project
            .set_clip_keyframe(clip, SCALE, seconds(at), value)
            .unwrap();
    }
    let still = take(SCALE, [2.0, 5.0], |_| 60.0.into());
    project.record_clip_knobs(clip, &[still], CALM).unwrap();
    for at in [2.0, 3.5, 5.0] {
        assert_eq!(number(&project, clip, SCALE, at), 60.0);
    }
}

/// Поверх связи рука ставит то, что видно: ведущая прибавляется уже потом.
#[test]
fn a_take_over_a_link_keeps_what_was_seen() {
    let (mut project, clip) = scene();
    let rotation = KeyframeParameter::Style(StyleParameter::Rotation);
    for (at, value) in [(0.0, 100.0), (10.0, 200.0)] {
        project
            .set_clip_keyframe(clip, SCALE, seconds(at), value)
            .unwrap();
    }
    let [source, reader] = [SCALE, rotation].map(|knob| KnobAddress { clip, knob });
    let mut lead = project.usual_lead(source, reader).unwrap();
    lead.way = LeadWay::OnTop;
    lead.scale = LeadScale::Numbers {
        from: [100.0, 200.0],
        to: [0.0, 100.0],
    };
    project.lead_clip_knob(clip, rotation, Some(lead)).unwrap();
    project.tie_together(&Knowledge::default());
    let hand = take(rotation, [1.0, 4.0], |at| (at as f32 * -10.0).into());
    project.record_clip_knobs(clip, &[hand], CALM).unwrap();
    project.tie_together(&Knowledge::default());
    for at in [1.0, 2.5, 4.0] {
        let shown = number(&project, clip, rotation, at);
        assert!((shown + at as f32 * 10.0).abs() < 1.6, "{at}: {shown}");
    }
}

/// Чем сильнее сглаживание и свободнее ключи, тем их меньше; начало и конец остаются на месте.
#[test]
fn care_decides_how_many_keys_there_are() {
    let shaky = |at: f64| (100.0 + at * 10.0 + (at * 31.0).sin() * 3.0) as f32;
    let recorded = |smoothing: f64, looseness: f32| {
        let (mut project, clip) = scene();
        let hand = take(SCALE, [0.0, 6.0], |at| shaky(at).into());
        let care = HandCare {
            smoothing: seconds(smoothing),
            looseness,
        };
        project.record_clip_knobs(clip, &[hand], care).unwrap();
        let ends = [0.0, 6.0].map(|at| number(&project, clip, SCALE, at));
        assert!((ends[0] - shaky(0.0)).abs() < 1e-3 && (ends[1] - shaky(6.0)).abs() < 1e-3);
        keys(&project, clip, SCALE).len()
    };
    let raw = recorded(0.0, 0.0);
    let usual = recorded(0.15, 0.004);
    let loose = recorded(0.3, 0.02);
    assert!(
        raw > 20 && usual < raw / 2 && loose < usual,
        "{raw}, {usual}, {loose}"
    );
}

#[test]
fn a_foreign_knob_and_an_empty_take_are_harmless() {
    let (mut project, clip) = scene();
    let before = project.clone();
    let stranger = KeyframeParameter::Effect {
        effect: crate::model::ids::EffectId::from_value(777),
        key: property::Id::new("radius").unwrap(),
    };
    let stranger = take(stranger, [0.0, 1.0], |at| (at as f32).into());
    assert!(project.record_clip_knobs(clip, &[stranger], CALM).is_err());
    let empty = KnobTake {
        parameter: SCALE,
        samples: Vec::new(),
    };
    let outcome = project.record_clip_knobs(clip, &[empty], CALM);
    assert_eq!(outcome, Ok(EditOutcome::Unchanged));
    assert_eq!(project, before);
}

/// Клип с путём, который уже записан: второй дубль поверх середины не рвёт его.
#[test]
fn a_second_take_joins_the_first() {
    let (mut project, clip) = scene();
    let position = KeyframeParameter::Position;
    for (at, x) in [(0.0, 0.0), (8.0, 800.0)] {
        let place = MaskVector::new(x, 0.0);
        project
            .set_clip_path_point(clip, seconds(at), place, Bend::Corner)
            .unwrap();
    }
    let hand = take(position, [3.0, 5.0], |at| {
        MaskVector::new(at as f32 * 100.0, (at as f32 - 3.0) * 50.0).into()
    });
    project.record_clip_knobs(clip, &[hand], CALM).unwrap();
    assert_eq!(keys(&project, clip, position), [0.0, 3.0, 5.0, 8.0]);
}

/// Место зоны копий мерят пикселями, как и место клипа: круг рукой — горсть ключей, а не ключ на кадр.
#[test]
fn a_zone_led_around_becomes_a_few_keys() {
    let (mut project, clip) = scene();
    project
        .set_clip_copies(clip, Some(Default::default()))
        .unwrap();
    project
        .add_copies_zone(clip, MaskVector::ZERO, 100.0)
        .unwrap();
    let zone = project.clip(clip).unwrap().copies().unwrap().zones().next();
    let place = KeyframeParameter::Copies(ZoneKnob::Place.id(zone.unwrap()));
    let hand = |at: f64| {
        let (sin, cos) = (at / 4.0 * std::f64::consts::TAU).sin_cos();
        MaskVector::new((300.0 * cos) as f32, (300.0 * sin) as f32)
    };
    let takes = [take(place, [1.0, 5.0], |at| hand(at).into())];
    project.record_clip_knobs(clip, &takes, CALM).unwrap();
    let count = keys(&project, clip, place).len();
    assert!((4..=40).contains(&count), "{count}");
    for at in [1.0, 1.7, 2.6, 3.3, 4.9] {
        let clip = project.clip(clip).unwrap();
        let shown = clip.copies().unwrap().zones_at(seconds(at))[0].place;
        let away = shown.minus(hand(at)).length();
        assert!(away < 10.0, "{at}: {away}");
    }
}
