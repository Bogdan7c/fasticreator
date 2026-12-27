use super::*;
use crate::{
    model::{
        ids::IdAllocator,
        keyframe::{Easing, EasingPreset},
        settings::ProjectSettings,
    },
    test_support::transition,
};

fn at(seconds: f64) -> Time {
    seconds_of(seconds)
}

/// Картинка в кадре 16:9.
fn picture() -> Actor {
    Actor::new(Subject::Picture, ProjectSettings::default().frame_size())
}

fn list(kinds: impl IntoIterator<Item = MotionKind>) -> ClipMotions {
    let mut ids = IdAllocator::default();
    let motions = kinds
        .into_iter()
        .map(|kind| Motion::new(ids.motion(), kind));
    ClipMotions::new(motions.collect())
}

fn moving(edge: Edge, movement: Movement) -> MotionKind {
    MotionKind::Move { edge, movement }
}

fn of_letters(edge: Edge, preset: MovePreset) -> ClipMotions {
    list([moving(edge, preset.movement(Subject::Letters))])
}

/// Позы пяти букв титра длиной десять секунд.
fn poses(motions: &ClipMotions, now: f64) -> Vec<Pose> {
    let units = motions.poses_at(at(now), at(10.0), Crowd::Alone, |_| 5);
    units.into_iter().flat_map(|unit| unit.poses).collect()
}

#[test]
fn a_typewriter_shows_letters_one_after_another_and_ends_in_time() {
    let motions = of_letters(Edge::In, MovePreset::Typewriter);
    let shown = |now| {
        let poses = poses(&motions, now);
        poses.iter().filter(|pose| pose.opacity > 0.0).count()
    };
    assert_eq!([shown(0.0), shown(0.35), shown(0.95)], [0, 1, 3]);
    assert!(
        poses(&motions, 1.5).is_empty(),
        "дальше текст стоит на месте"
    );
}

/// Появление приводит клип ровно на то место, которое задали ручки.
#[test]
fn every_move_starts_at_its_pose_and_ends_at_rest() {
    for subject in [Subject::Letters, Subject::Picture] {
        for preset in MovePreset::for_subject(subject) {
            for order in MoveOrder::OF_PARTS {
                let mut movement = preset.movement(subject);
                movement.order = order;
                let length = movement.duration.as_secs_f64();
                let motions = list([moving(Edge::In, movement)]);
                let first = poses(&motions, 0.0);
                assert!(
                    first.iter().all(|pose| *pose == movement.pose),
                    "{preset:?} {first:?}"
                );
                // У печатной машинки последняя буква появляется ровно в конце.
                let is_smooth = preset != MovePreset::Typewriter;
                for pose in poses(&motions, length * 0.99999)
                    .iter()
                    .filter(|_| is_smooth)
                {
                    assert!((pose.opacity - 100.0).abs() < 0.5, "{preset:?} {pose:?}");
                    assert!(pose.x.abs() + pose.y.abs() < 1.0, "{preset:?} {pose:?}");
                    assert!((pose.scale - 100.0).abs() < 1.0, "{preset:?} {pose:?}");
                }
                assert!(poses(&motions, length).is_empty());
            }
        }
    }
}

#[test]
fn leaving_mirrors_appearing() {
    let motions = of_letters(Edge::Out, MovePreset::Rise);
    assert!(poses(&motions, 5.0).is_empty());
    let start = poses(&motions, 9.2 + 1e-4);
    assert!(start.iter().all(|pose| pose.opacity > 99.0));
    let end = poses(&motions, 10.0);
    assert!(end.iter().all(|pose| pose.opacity == 0.0 && pose.y == 60.0));
    // Первой уходит первая буква.
    let middle = poses(&motions, 9.5);
    assert!(middle[0].opacity < middle[4].opacity);
}

#[test]
fn a_short_clip_shares_its_time_between_both_edges() {
    let long = moving(Edge::In, MovePreset::Fade.movement(Subject::Picture)).with_length(at(3.0));
    let leaving =
        moving(Edge::Out, MovePreset::Fade.movement(Subject::Picture)).with_length(at(1.0));
    let motions = list([long, leaving]);
    let clip = at(2.0);
    let opacity = |now: f64| motions.pose_at(at(now), clip, picture()).opacity;
    // Три к одному: полторы секунды появлению, половина уходу.
    assert_eq!(motions.edge_length(Edge::In, clip), at(1.5));
    assert_eq!(motions.edge_length(Edge::Out, clip), at(0.5));
    assert_eq!(opacity(0.0), 0.0);
    assert!((opacity(0.75) - 50.0).abs() < 1.0);
    assert!((opacity(1.5) - 100.0).abs() < 1.0);
    assert!((opacity(1.75) - 50.0).abs() < 1.0);
    // Клип снова длинный — движения снова своей длины.
    assert_eq!(motions.edge_length(Edge::In, at(9.0)), at(3.0));
}

#[test]
fn a_random_order_is_always_the_same_and_uses_every_place() {
    let mut movement = MovePreset::Rise.movement(Subject::Letters);
    movement.order = MoveOrder::Random;
    movement.overlap = 0.0;
    let motions = list([moving(Edge::In, movement)]);
    let arrived = |now| -> Vec<bool> {
        let poses = poses(&motions, now);
        poses.iter().map(|pose| pose.opacity > 0.0).collect()
    };
    assert_eq!(arrived(0.3), arrived(0.3));
    let counts = [0.1, 0.26, 0.42, 0.58, 0.74].map(|now| {
        let arrived = arrived(now);
        arrived.iter().filter(|shown| **shown).count()
    });
    assert_eq!(counts, [1, 2, 3, 4, 5]);
}

#[test]
fn cycles_stay_readable_and_repeat() {
    for kind in CycleKind::ALL {
        let motions = list([MotionKind::Cycle(Cycle::new(kind, Subject::Letters))]);
        for step in 0..190 {
            for pose in poses(&motions, f64::from(step) * 0.05) {
                assert!((80.0..=120.0).contains(&pose.scale), "{kind:?}");
                assert!(pose.x.abs() <= 30.0 && pose.y.abs() <= 30.0, "{kind:?}");
            }
        }
    }
}

/// Картинка на весь кадр закрывает его в любой момент, как бы её ни трясло и ни крутило.
#[test]
fn covered_edges_never_show() {
    let strong = |kind| {
        MotionKind::Cycle(Cycle {
            strength: 200.0,
            edges: Edges::Covered,
            ..Cycle::new(kind, Subject::Picture)
        })
    };
    let everywhere = MotionKind::Travel(Travel {
        x: 3.0,
        y: -2.0,
        zoom: 0.0,
        turn: 25.0,
        edges: Edges::Covered,
    });
    let moving = CycleKind::ALL
        .into_iter()
        .filter(|kind| *kind != CycleKind::Blink)
        .map(strong);
    let (width, height) = (16.0_f32, 9.0_f32);
    for kind in moving.chain([everywhere]) {
        assert!(kind.may_bare_edges());
        for step in 0..100 {
            let pose = kind.pose_at(at(f64::from(step) * 0.1), at(10.0), picture());
            let scale = pose.scale / 100.0;
            let (sine, cosine) = pose.rotation.to_radians().sin_cos();
            // Каждый угол кадра лежит внутри картинки, если смотреть из её осей.
            for (x, y) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
                let x = x * width - pose.x / 100.0 * width;
                let y = y * height - pose.y / 100.0 * height;
                let along = (x * cosine + y * sine) / scale;
                let across = (y * cosine - x * sine) / scale;
                assert!(
                    along.abs() <= width / 2.0 + 1e-3 && across.abs() <= height / 2.0 + 1e-3,
                    "{kind:?} {pose:?}: {along} {across}"
                );
            }
        }
    }
}

#[test]
fn motions_add_up_and_a_switched_off_one_does_nothing() {
    let grow = MotionKind::Travel(TravelPreset::Grow.travel(Subject::Picture));
    let turn = MotionKind::Travel(TravelPreset::Turn.travel(Subject::Picture));
    let motions = list([grow, turn]);
    let pose = |motions: &ClipMotions| motions.pose_at(at(2.0), at(9.0), picture());
    let both = pose(&motions);
    assert_eq!((both.scale, both.rotation), (104.0, 20.0));
    let mut off = motions.as_slice().to_vec();
    off[1] = off[1].clone().switched(false);
    let one = pose(&ClipMotions::new(off));
    assert_eq!((one.scale, one.rotation), (104.0, 0.0));
}

#[test]
fn an_edited_move_is_no_longer_a_preset_but_keeps_its_name() {
    for subject in [Subject::Letters, Subject::Picture] {
        for preset in MovePreset::for_subject(subject) {
            let mut movement = preset.movement(subject);
            movement.duration = at(4.0);
            assert_eq!(MovePreset::of(&movement, subject), Some(preset));
            movement.order = MoveOrder::Random;
            assert_eq!(MovePreset::of(&movement, subject), None);
            assert_eq!(MovePreset::nearest(&movement, subject), Some(preset));
            movement.pose.rotation += 7.0;
            assert_eq!(MovePreset::nearest(&movement, subject), None);
        }
    }
}

#[test]
fn a_bounce_passes_its_place_and_returns() {
    let mut movement = MovePreset::Slide.movement(Subject::Picture);
    assert_eq!(movement.bounce(), Some(0.0));
    let furthest = |movement: Movement| {
        let kind = moving(Edge::In, movement);
        let steps = (0..100).map(|step| f64::from(step) / 100.0 * 0.6);
        let x = steps.map(|now| kind.pose_at(at(now), at(5.0), picture()).x);
        x.fold(f32::MIN, f32::max)
    };
    assert!(furthest(movement) <= 1e-3);
    movement.set_bounce(60.0);
    assert!((movement.bounce().unwrap() - 60.0).abs() < 0.01);
    assert!(furthest(movement) > 2.0);
    // Нарисованная руками плавность отскоком не притворяется.
    movement.easing = Easing::Hold;
    assert_eq!(movement.bounce(), None);
    movement.easing = EasingPreset::Linear.easing();
    assert_eq!(movement.bounce(), None);
}

/// Каждая ручка читает то, что в неё записали, и не трогает чужого.
#[test]
fn every_knob_reads_back_what_was_written() {
    let kinds = [
        moving(Edge::In, MovePreset::Pop.movement(Subject::Letters)),
        moving(Edge::In, MovePreset::Draw.movement(Subject::Graphic)),
        MotionKind::Join {
            edge: Edge::Out,
            duration: at(1.0),
            effect: transition("cross_dissolve"),
        },
        MotionKind::Cycle(Cycle::new(CycleKind::Pulse, Subject::Picture)),
        MotionKind::Cycle(Cycle {
            unit: TextUnit::Copy,
            ..Cycle::new(CycleKind::Pulse, Subject::Picture)
        }),
        MotionKind::Travel(TravelPreset::Drift.travel(Subject::Picture)),
    ];
    for parameter in MotionParameter::ALL {
        let own = kinds.iter().filter(|kind| parameter.read(kind).is_some());
        let mut count = 0;
        for kind in own {
            let limits = parameter.described().limits();
            let value = limits.least + (limits.most - limits.least) * 0.4;
            let mut changed = kind.clone();
            parameter.write(&mut changed, value);
            let read = parameter.read(&changed).unwrap();
            assert!(
                (read - value).abs() <= value.abs().max(1.0) * 1e-3,
                "{parameter:?}: {read} вместо {value}"
            );
            count += 1;
        }
        assert!(count > 0, "ручка {parameter:?} никому не принадлежит");
        for stranger in kinds.iter().filter(|kind| parameter.read(kind).is_none()) {
            let mut same = stranger.clone();
            parameter.write(&mut same, 1.0);
            assert_eq!(same, *stranger);
        }
    }
}

#[test]
fn a_layer_only_fades() {
    let fades = moving(Edge::In, MovePreset::Fade.movement(Subject::Layer));
    let slides = moving(Edge::In, MovePreset::Slide.movement(Subject::Picture));
    let pulses = MotionKind::Cycle(Cycle::new(CycleKind::Pulse, Subject::Picture));
    assert!(fades.suits(Subject::Layer));
    assert!(!slides.suits(Subject::Layer) && !pulses.suits(Subject::Layer));
}

/// По копиям появление идёт от первой в очереди к последней: первая уже на месте, когда последняя только
/// собирается. С полным перекрытием все движутся разом.
#[test]
fn an_entrance_runs_along_the_queue_of_copies() {
    let mut kind = MotionKind::Move {
        edge: Edge::In,
        movement: MovePreset::Pop.movement(Subject::Drawing),
    };
    kind.go_by_copies(CopiesMove::InTurn);
    let turns = |overlap: f32, seconds: f64| {
        let mut kind = kind.clone();
        MotionParameter::Overlap.write(&mut kind, overlap);
        MotionParameter::Length.write(&mut kind, 1.0);
        let motions = ClipMotions::new(vec![Motion::new(MotionId::from_value(1), kind)]);
        let actor = Actor::new(Subject::Drawing, FrameSize::new(1920, 1080).unwrap());
        let turns = motions.turns_at((at(seconds), at(10.0)), actor, 50, |_| true);
        turns.into_iter().next().map(|turn| turn.poses)
    };
    let middle = turns(30.0, 0.5).unwrap();
    let size = |poses: &[Pose], place: usize| poses[place].scale;
    assert_eq!(size(&middle, 0), 100.0);
    assert_eq!(
        size(&middle, middle.len() - 1),
        size(&turns(30.0, 0.0).unwrap(), 0)
    );
    let together = turns(100.0, 0.5).unwrap();
    assert_eq!(together.first(), together.last());
    assert!(turns(30.0, 2.0).is_none(), "появление кончилось");
}

/// Повторяющееся движение доходит до последней копии ровно за своё время. Повторённый клип целиком при этом
/// стоит, а без копий то же движение ведёт его самого.
#[test]
fn a_cycle_crosses_the_copies_in_its_time() {
    let mut kind = MotionKind::Cycle(Cycle::new(CycleKind::Pulse, Subject::Drawing));
    kind.go_by_copies(CopiesMove::InTurn);
    MotionParameter::Crossing.write(&mut kind, 0.4);
    let motions = ClipMotions::new(vec![Motion::new(MotionId::from_value(1), kind)]);
    let actor = Actor::new(Subject::Drawing, FrameSize::new(1920, 1080).unwrap());
    let poses = |seconds: f64| {
        let mut turns = motions.turns_at((at(seconds), at(10.0)), actor, 9, |_| true);
        turns.remove(0).poses
    };
    let near = |one: f32, other: f32| (one - other).abs() < 0.01;
    assert!(near(poses(2.4).last().unwrap().scale, poses(2.0)[0].scale));
    assert!(!near(poses(2.4)[0].scale, poses(2.0)[0].scale));
    let whole = |crowd| motions.pose_at(at(2.2), at(10.0), actor.among(crowd));
    assert_eq!(whole(Crowd::Copied), Pose::REST);
    assert_ne!(whole(Crowd::Alone), Pose::REST);
}
