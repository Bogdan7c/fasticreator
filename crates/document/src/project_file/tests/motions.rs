//! Движения клипа в файле: каждый вид возвращается без потерь, негодный файл называет ошибку.
use crate::model::knowledge::Knowledge;
use crate::{
    model::{
        ear::{Ear, EarParameter, EarSource, Hears},
        ids::ClipId,
        keyframe::{Easing, KeyframeParameter, RepeatWay, Spring, StyleParameter},
        mask::MaskVector,
        motion::{
            CopiesMove, Cycle, CycleKind, Edge, MotionKind, MotionParameter, MoveOrder, MovePreset,
            Subject, TextUnit, TravelPreset,
        },
        motion_blur::{BlurSamples, ClipBlur, MotionBlur, ShutterAngle},
        project::{
            ClipEnds, ClipSpec, EndLengths, EndMarks, LinkPolicy, MotionEdit, Project, TrackKind,
        },
        settings::KeepEnds,
        time::{Time, TimeRange},
    },
    project_file::{
        motions::{style_motions_file, style_motions_of},
        read::decode,
        write::encode,
    },
    test_support::transition,
};
use property::KnobValue;
use serde_json::Value;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Титр, у которого есть движение каждого вида и ни одной заводской ручки.
fn moving() -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, seconds(6.0)).unwrap();
    let clip = project
        .add_clip(track, ClipSpec::text("title", "Раз два", range))
        .unwrap();
    let letters = Subject::Letters;
    let mut drop = MovePreset::Drop.movement(letters);
    (drop.unit, drop.order, drop.easing) = (TextUnit::Line, MoveOrder::Random, Easing::Hold);
    let mut kinds = vec![
        MotionKind::Move {
            edge: Edge::In,
            movement: MovePreset::Pop.movement(letters),
        },
        MotionKind::Move {
            edge: Edge::Out,
            movement: drop,
        },
        MotionKind::Join {
            edge: Edge::Out,
            duration: seconds(0.7),
            effect: transition("wipe"),
        },
    ];
    kinds.extend(CycleKind::ALL.map(|kind| MotionKind::Cycle(Cycle::new(kind, Subject::Picture))));
    let mut ear = Ear::new(EarSource::Track(track), (300.0, 700.0));
    for parameter in EarParameter::ALL {
        let value = parameter.read(&ear) + 0.21;
        parameter.write(&mut ear, value);
    }
    ear.hears = Hears::Loudness;
    let shake = Cycle::new(CycleKind::Shake, Subject::Letters);
    kinds.push(MotionKind::Cycle(shake.heard_by(ear)));
    kinds.extend(TravelPreset::ALL.map(|one| MotionKind::Travel(one.travel(Subject::Picture))));
    for mut kind in kinds {
        for parameter in MotionParameter::ALL {
            // Отскок переписал бы плавность, нарисованную руками.
            if let Some(value) = parameter
                .read(&kind)
                .filter(|_| parameter != MotionParameter::Bounce)
            {
                parameter.write(&mut kind, value + 0.37);
            }
        }
        project
            .edit_clip_motion(clip, MotionEdit::Add(kind), &Knowledge::default())
            .unwrap();
    }
    let second = project.clip(clip).unwrap().motions().as_slice()[1].id();
    let off = MotionEdit::Switch {
        motion: second,
        is_on: false,
    };
    project
        .edit_clip_motion(clip, off, &Knowledge::default())
        .unwrap();
    (project, clip)
}

#[test]
fn every_motion_survives_the_file() {
    let (mut project, clip) = moving();
    // У правой половины движения уже идут: их начало лежит раньше клипа.
    let right = project
        .split_clips(&[clip], seconds(2.5), LinkPolicy::IgnoreLinks)
        .unwrap()[0];
    let opened = decode(&encode(&project).unwrap()).unwrap();
    for clip in [clip, right] {
        let motions = |project: &Project| project.clip(clip).unwrap().motions().clone();
        assert!(motions(&project).as_slice().len() > 7);
        assert_eq!(motions(&opened), motions(&project));
    }
    // Новое движение не займёт номер старого.
    let mut opened = opened;
    let known = opened.clip(right).unwrap().motions().clone();
    let fade = MotionKind::Move {
        edge: Edge::In,
        movement: MovePreset::Fade.movement(Subject::Letters),
    };
    opened
        .edit_clip_motion(clip, MotionEdit::Add(fade), &Knowledge::default())
        .unwrap();
    let added = opened.clip(clip).unwrap().motions().as_slice().last();
    assert!(known.get(added.unwrap().id()).is_none());
}

/// Движение по копиям помнит порядок и время волны.
#[test]
fn a_wave_over_copies_survives_the_file() {
    let (mut project, clip) = moving();
    let mut cycle = MotionKind::Cycle(Cycle::new(CycleKind::Swing, Subject::Letters));
    let mut leaving = MotionKind::Move {
        edge: Edge::Out,
        movement: MovePreset::Pop.movement(Subject::Letters),
    };
    for kind in [&mut cycle, &mut leaving] {
        kind.go_by_copies(CopiesMove::InTurn);
    }
    if let MotionKind::Cycle(cycle) = &mut cycle {
        (cycle.order, cycle.crossing) = (MoveOrder::TopToBottom, seconds(2.5));
    }
    let edit = MotionEdit::Replace(vec![cycle.clone(), leaving.clone()]);
    project
        .edit_clip_motion(clip, edit, &Knowledge::default())
        .unwrap();
    let opened = decode(&encode(&project).unwrap()).unwrap();
    let motions = opened.clip(clip).unwrap().motions().as_slice();
    let kinds: Vec<_> = motions.iter().map(|motion| motion.kind().clone()).collect();
    assert_eq!(kinds, [cycle, leaving]);
}

/// Как клип держит края, хранит и он сам, и проект.
#[test]
fn kept_ends_survive_the_file() {
    let (mut project, clip) = moving();
    let settings = project.settings().with_keep_ends(KeepEnds::Everything);
    project.set_settings(settings);
    let placed = EndMarks::Placed(EndLengths {
        entrance: seconds(1.0),
        exit: seconds(0.5),
    });
    for ends in [
        ClipEnds::ByKind,
        ClipEnds::Loose,
        ClipEnds::Kept(EndMarks::Auto),
        ClipEnds::Kept(placed),
    ] {
        project.set_clip_ends(clip, ends).unwrap();
        let opened = decode(&encode(&project).unwrap()).unwrap();
        assert_eq!(opened.clip(clip).unwrap().ends(), ends);
        assert_eq!(opened.settings(), project.settings());
    }
}

/// Пружина, её отрезанный кусок и повтор числа, пути и ручки читаются такими же.
#[test]
fn springs_and_repeats_survive_the_file() {
    let (mut project, clip) = moving();
    let spring = Easing::Spring(Spring::new(0.27).unwrap());
    let scale = KeyframeParameter::Style(StyleParameter::Scale);
    for (parameter, values) in [
        (scale, [KnobValue::from(20.0), KnobValue::from(90.0)]),
        (
            KeyframeParameter::Position,
            [[0.0, 0.0], [300.0, 50.0]].map(|[x, y]| MaskVector::new(x, y).into()),
        ),
    ] {
        for (at, value) in [0.1, 0.5].into_iter().zip(values) {
            project
                .set_clip_keyframe(clip, parameter, seconds(at), value)
                .unwrap();
        }
        project
            .set_clip_keyframe_easing(clip, parameter, seconds(0.1), spring)
            .unwrap();
        // Ключ посреди пружины делит её на два куска.
        project
            .set_clip_keyframe(clip, parameter, seconds(0.3), {
                let clip = project.clip(clip).unwrap();
                let at = clip.key_on_timeline(seconds(0.3));
                clip.parameter_at(parameter, at).unwrap()
            })
            .unwrap();
        project
            .repeat_clip_keyframes(clip, parameter, Some(RepeatWay::BackAndForth))
            .unwrap();
    }
    let opened = decode(&encode(&project).unwrap()).unwrap();
    let (before, after) = (project.clip(clip).unwrap(), opened.clip(clip).unwrap());
    assert_eq!(after.keyframes(), before.keyframes());
    assert!(after.keyframe_track(scale).unwrap().cycle().is_some());
}

#[test]
fn a_still_clip_writes_nothing_about_motions() {
    let (mut project, clip) = moving();
    project
        .edit_clip_motion(clip, MotionEdit::Replace(Vec::new()), &Knowledge::default())
        .unwrap();
    let text = String::from_utf8(encode(&project).unwrap()).unwrap();
    assert!(!text.contains("motions"), "{text}");
}

#[test]
fn a_repeated_number_and_an_endless_move_are_refused() {
    let (project, _) = moving();
    let file: Value = serde_json::from_slice(&encode(&project).unwrap()).unwrap();
    let motions = "/project/tracks/0/clips/0/motions";
    let broken = |change: &dyn Fn(&mut Value)| {
        let mut file = file.clone();
        change(file.pointer_mut(motions).expect("движения в файле"));
        decode(&serde_json::to_vec(&file).unwrap())
    };
    assert!(broken(&|_| {}).is_ok());
    let repeated = broken(&|motions| motions[1]["id"] = motions[0]["id"].clone());
    assert!(repeated.is_err());
    // Движение без длины не показать: клип открывается без него.
    let endless = broken(&|motions| motions[0]["duration_ticks"] = 0.into()).unwrap();
    let left = endless.tracks()[0].clips()[0].motions().as_slice().len();
    let all = project.tracks()[0].clips()[0].motions().as_slice().len();
    assert_eq!(left, all - 1);
}

/// Вид титра уходит в другие проекты, а номер дорожки значит что-то только в своём.
#[test]
fn a_saved_look_listens_to_everything() {
    let (project, clip) = moving();
    let kinds = project.clip(clip).unwrap().motions().kinds();
    let taken = style_motions_of(&style_motions_file(&kinds)).unwrap();
    let ears: Vec<_> = taken.iter().filter_map(MotionKind::ear).collect();
    assert_eq!(ears.len(), 1);
    assert_eq!(ears[0].from, EarSource::Everything);
    assert!((ears[0].low - 300.21).abs() < 1e-3);
}

#[test]
fn motion_blur_survives_the_file_and_silly_numbers_are_corrected() {
    let (mut project, clip) = moving();
    let usual = String::from_utf8(encode(&project).unwrap()).unwrap();
    assert!(!usual.contains("blur\": {") && !usual.contains("motion_blur"));
    let blur = MotionBlur {
        enabled: false,
        angle: ShutterAngle::new(270),
        samples: BlurSamples::new(40),
    };
    project.set_settings(project.settings().with_motion_blur(blur));
    for own in [ClipBlur::Off, ClipBlur::Own(ShutterAngle::new(45))] {
        project.set_clips_blur(&[clip], own).unwrap();
        let bytes = encode(&project).unwrap();
        let opened = decode(&bytes).unwrap();
        assert_eq!(opened.settings().motion_blur(), blur);
        assert_eq!(opened.clip(clip).unwrap().blur(), own);
    }
    let text = String::from_utf8(encode(&project).unwrap()).unwrap();
    let odd = text
        .replace("270", "9000")
        .replace("\"samples\": 40", "\"samples\": 1");
    assert_ne!(odd, text);
    let opened = decode(odd.as_bytes()).unwrap().settings().motion_blur();
    assert_eq!((opened.angle.degrees(), opened.samples.count()), (720, 8));
}
