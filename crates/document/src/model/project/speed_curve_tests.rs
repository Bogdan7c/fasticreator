//! Клип, у которого скорость меняется по ходу: монтажные правки его картинку не сдвигают.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    keyframe::{EasingPreset, KeyframeParameter, StyleParameter},
    media::{MediaSourceSpec, MediaStreams},
    speed_curve::{SpeedPoint, SpeedRamp},
};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Обычный ход, с третьей секунды материала втрое медленнее, с пятой — вчетверо быстрее.
fn ramped() -> SpeedCurve {
    let point = |at, speed| SpeedPoint {
        at: secs(at),
        speed: Speed::from_multiplier(speed).unwrap(),
        ramp: SpeedRamp {
            before: secs(0.4),
            after: secs(0.6),
            easing: EasingPreset::SmoothBoth.easing(),
        },
    };
    SpeedCurve::new(Speed::NORMAL, vec![point(3.0, 0.3), point(5.0, 4.0)]).unwrap()
}

/// Клип с 1-й по 9-ю секунду двенадцатисекундного файла, уже с кривой.
fn montage(motion: ClipMotion) -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Video, "V1");
    let streams = MediaStreams::only(MediaKind::Video);
    let source = project
        .add_source(MediaSourceSpec::new("clip", streams, secs(12.0)))
        .unwrap();
    let range = TimeRange::new(secs(2.0), secs(10.0)).unwrap();
    let spec = ClipSpec::media("clip", source, range, secs(1.0), Speed::NORMAL);
    let clip = project.add_clip(track, spec).unwrap();
    if motion == ClipMotion::Reverse {
        project
            .set_clips_reversed(&[clip], true, LinkPolicy::IgnoreLinks)
            .unwrap();
    }
    project.set_clip_speed(clip, ramped()).unwrap();
    (project, clip)
}

fn shown(project: &Project, clip: ClipId, at: Time) -> Time {
    project.clip(clip).unwrap().source_time_at(at)
}

/// На быстром участке тик монтажа — несколько тиков материала; отсчёт звука — 735.
fn same_moment(left: Time, right: Time) {
    assert!(
        (left.ticks() - right.ticks()).abs() <= 40,
        "{left:?} и {right:?}"
    );
}

const BOTH_WAYS: [ClipMotion; 2] = [ClipMotion::Forward, ClipMotion::Reverse];

#[test]
fn the_curve_keeps_the_material_and_sets_the_length() {
    for motion in BOTH_WAYS {
        let (project, clip) = montage(motion);
        let clip = project.clip(clip).unwrap();
        let expected = ramped().length_between(secs(1.0), secs(9.0));
        assert_eq!(clip.duration(), expected, "{motion:?}");
        same_moment(clip.source_range().start(), secs(1.0));
        same_moment(clip.source_range().end(), secs(9.0));
        let (first, last) = match motion {
            ClipMotion::Reverse => (9.0, 1.0),
            _ => (1.0, 9.0),
        };
        same_moment(clip.source_time_at(clip.start()), secs(first));
        same_moment(clip.source_time_at(clip.end()), secs(last));
        for step in 1..80 {
            let source = secs(1.0 + f64::from(step) / 10.0);
            same_moment(clip.source_time_at(clip.timeline_time_of(source)), source);
        }
    }
}

/// Отрезки, по которым идут движок и таймлайн, показывают то же, что и сам клип.
#[test]
fn stretches_repeat_the_clip_moment_by_moment() {
    for motion in BOTH_WAYS {
        let (project, id) = montage(motion);
        let clip = project.clip(id).unwrap();
        let stretches = clip.stretches();
        assert!(
            stretches
                .windows(2)
                .all(|pair| pair[0].offset <= pair[1].offset)
        );
        // И за краями клипа: туда заглядывают переходы.
        for step in -10..140 {
            let offset = secs(f64::from(step) / 10.0);
            let next = stretches.partition_point(|stretch| stretch.offset <= offset);
            let stretch = stretches[next.saturating_sub(1)];
            let passed = (offset.ticks() - stretch.offset.ticks()) as f64 * stretch.speed;
            let source = Time::from_ticks(stretch.source.ticks() + passed.round() as i64);
            let at = Time::from_ticks(clip.start().ticks() + offset.ticks());
            same_moment(source, clip.source_time_at(at));
        }
    }
}

#[test]
fn a_cut_and_a_trim_do_not_move_the_picture() {
    for motion in BOTH_WAYS {
        let (whole, clip) = montage(motion);
        let start = whole.clip(clip).unwrap().start().as_secs_f64();
        let end = whole.clip(clip).unwrap().end().as_secs_f64();
        for step in 1..20 {
            let at = secs(start + (end - start) * f64::from(step) / 20.0);
            let mut cut = whole.clone();
            let right = cut.split_clip(clip, at).unwrap();
            for probe in 0..100 {
                let moment = secs(start + (end - start) * f64::from(probe) / 100.0);
                let half = if moment < at { clip } else { right };
                same_moment(shown(&cut, half, moment), shown(&whole, clip, moment));
            }
            // Правую половину можно растянуть обратно до начала целого клипа.
            cut.delete_clip(clip, &Knowledge::default()).unwrap();
            cut.trim_clip(right, ClipEdge::Start, secs(start)).unwrap();
            same_moment(
                shown(&cut, right, secs(start)),
                shown(&whole, clip, secs(start)),
            );
        }
    }
}

#[test]
fn keys_stay_on_their_frames_when_the_speed_changes() {
    let position = KeyframeParameter::Style(StyleParameter::PositionX);
    for motion in BOTH_WAYS {
        let (mut project, clip) = montage(motion);
        project.set_clip_speed(clip, Speed::NORMAL.into()).unwrap();
        for (at, value) in [(0.0, 0.0), (1.5, 10.0), (3.0, 20.0), (7.5, 30.0)] {
            project
                .set_clip_keyframe(clip, position, secs(at), value)
                .unwrap();
        }
        let pictures = |project: &Project| -> Vec<(Time, f32)> {
            let clip = project.clip(clip).unwrap();
            let keys = clip.keyframe_track(position).unwrap().keys();
            keys.into_iter()
                .map(|key| {
                    let shown = clip.source_time_at(clip.key_on_timeline(key.at));
                    (shown, key.value.unwrap())
                })
                .collect()
        };
        let before = pictures(&project);
        for speed in [
            ramped(),
            Speed::from_multiplier(2.0).unwrap().into(),
            ramped(),
        ] {
            project.set_clip_speed(clip, speed).unwrap();
            let after = pictures(&project);
            assert_eq!(after.len(), before.len());
            for (old, new) in before.iter().zip(&after) {
                same_moment(old.0, new.0);
                assert_eq!(old.1, new.1);
            }
            assert!(project.clip(clip).unwrap().validate_animation().is_ok());
        }
    }
}

#[test]
fn slipping_moves_the_window_and_stops_at_the_material() {
    for motion in BOTH_WAYS {
        let (mut project, clip) = montage(motion);
        let timeline = project.clip(clip).unwrap().timeline();
        let trim = project
            .plan_fine_trim(FineTrimKind::Slip { clip }, LinkPolicy::IgnoreLinks)
            .unwrap();
        let room = project.fine_trim_room(&trim).unwrap();
        for wanted in [-100.0, 100.0] {
            let by = room.clamp(secs(wanted));
            assert_ne!(by, Time::ZERO);
            let mut slipped = project.clone();
            slipped.fine_trim(&trim, by).unwrap();
            let moved = slipped.clip(clip).unwrap();
            assert_eq!(moved.timeline(), timeline, "место на монтаже прежнее");
            let used = moved.source_range();
            let edge = (used.start().as_secs_f64()).min(12.0 - used.end().as_secs_f64());
            assert!((-1e-6..1e-4).contains(&edge), "{motion:?} {wanted}: {edge}");
        }
        // Туда и обратно — на прежнее место.
        project.fine_trim(&trim, secs(0.5)).unwrap();
        project.fine_trim(&trim, secs(-0.5)).unwrap();
        same_moment(project.clip(clip).unwrap().source_start(), secs(1.0));
    }
}

#[test]
fn a_frozen_frame_of_a_ramped_clip_stands_still() {
    let (mut project, clip) = montage(ClipMotion::Forward);
    let at = secs(5.0);
    let source = shown(&project, clip, at);
    let still = project
        .freeze_frame(clip, at, secs(2.0), LinkPolicy::IgnoreLinks)
        .unwrap();
    let frozen = project.clip(still).unwrap();
    assert_eq!(frozen.source_time_at(secs(6.0)), source);
    assert!(frozen.speed().constant().is_some());
    assert_eq!(frozen.stretches().len(), 1);
    assert_eq!(frozen.stretches()[0].speed, 0.0);
}

/// Слишком быстрый клип стал бы короче кадра: правка отклоняется, документ прежний.
#[test]
fn a_curve_cannot_squeeze_a_clip_out_of_sight() {
    let (mut project, clip) = montage(ClipMotion::Forward);
    project.trim_clip(clip, ClipEdge::End, secs(2.05)).unwrap();
    let before = project.clone();
    let fast = Speed::from_multiplier(10.0).unwrap();
    assert_eq!(
        project.set_clip_speed(clip, fast.into()),
        Err(ClipOpError::TooShortForSpeed)
    );
    assert!(project == before);
}

/// Сколько скорость ни меняй, обычная возвращает клипу целое число кадров.
#[test]
fn going_back_to_the_normal_speed_returns_to_the_frame_grid() {
    for motion in BOTH_WAYS {
        let (mut project, clip) = montage(motion);
        let speeds: Vec<SpeedCurve> = vec![
            Speed::from_multiplier(1.3).unwrap().into(),
            ramped(),
            Speed::from_multiplier(9.7).unwrap().into(),
            ramped().accelerated(2.3),
            Speed::NORMAL.into(),
        ];
        for round in 0..30 {
            for speed in &speeds {
                project.set_clip_speed(clip, speed.clone()).unwrap();
                let used = project.clip(clip).unwrap().source_range();
                assert!(used.end() <= secs(12.0));
            }
            let length = project.clip(clip).unwrap().duration();
            assert_eq!(length, secs(8.0), "{motion:?}, круг {round}");
        }
    }
}
