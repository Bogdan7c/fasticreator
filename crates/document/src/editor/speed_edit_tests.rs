use super::*;
use crate::model::{
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    project::{ClipSpec, TrackKind},
    speed_curve::{SpeedPoint, SpeedRamp},
    time::TimeRange,
};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn times(value: f32) -> Speed {
    Speed::from_multiplier(value).unwrap()
}

/// Десять секунд материала: обычный ход, с четвёртой секунды замедление, с шестой ускорение.
fn clip(motion: ClipMotion) -> (Project, crate::model::ids::ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Video, "V1");
    let streams = MediaStreams::only(MediaKind::Video);
    let source = project
        .add_source(MediaSourceSpec::new("clip", streams, secs(10.0)))
        .unwrap();
    let range = TimeRange::new(secs(1.0), secs(11.0)).unwrap();
    let spec = ClipSpec::media("clip", source, range, Time::ZERO, Speed::NORMAL);
    let clip = project.add_clip(track, spec).unwrap();
    let backward = motion == ClipMotion::Reverse;
    project
        .set_clips_reversed(&[clip], backward, LinkPolicy::IgnoreLinks)
        .unwrap();
    let ramp = SpeedRamp {
        before: secs(0.5),
        after: secs(0.5),
        ..SpeedRamp::default()
    };
    let point = |at, speed| SpeedPoint {
        at: secs(at),
        speed: times(speed),
        ramp,
    };
    let curve = SpeedCurve::new(Speed::NORMAL, vec![point(4.0, 0.25), point(6.0, 4.0)]).unwrap();
    project.set_clip_speed(clip, curve).unwrap();
    (project, clip)
}

fn shift(time: f64, times: f64) -> GripShift {
    GripShift {
        time: secs(time),
        times,
    }
}

const GAP: Time = Time::from_ticks(crate::model::time::TICKS_PER_SECOND / 25);

/// Точка и края перехода стоят под рукой и после того, как клип сменил длину.
#[test]
fn a_dragged_grip_stays_under_the_hand() {
    use RampSide::{After, Before};
    for motion in [ClipMotion::Forward, ClipMotion::Reverse] {
        let (project, id) = clip(motion);
        let before = project.clip(id).unwrap();
        let place = |project: &Project, grip: SpeedGrip| {
            let clip = project.clip(id).unwrap();
            let source = match grip {
                SpeedGrip::Point(point) => clip.speed().points()[point].at,
                SpeedGrip::Ramp(point, Before) => clip.speed().ramp_span(point).unwrap().0,
                SpeedGrip::Ramp(point, After) => clip.speed().ramp_span(point).unwrap().1,
                SpeedGrip::Section(_) => unreachable!(),
            };
            clip.timeline_time_of(source).as_secs_f64()
        };
        for grip in [
            SpeedGrip::Point(0),
            SpeedGrip::Point(1),
            SpeedGrip::Ramp(0, Before),
            SpeedGrip::Ramp(0, After),
            SpeedGrip::Ramp(1, Before),
        ] {
            for by in [-0.4, -0.1, 0.1, 0.4] {
                let curve = dragged_curve(before, grip, shift(by, 1.0), GAP);
                let mut edited = project.clone();
                edited.set_clip_speed(id, curve).unwrap();
                let moved = place(&edited, grip) - place(&project, grip);
                assert!(
                    (moved - by).abs() < 0.001,
                    "{motion:?} {grip:?}: {moved} вместо {by}"
                );
            }
            let still = dragged_curve(before, grip, shift(0.0, 1.0), GAP);
            assert_eq!(&still, before.speed());
        }
    }
}

#[test]
fn grips_stop_at_the_clip_and_at_their_neighbours() {
    let (mut project, id) = clip(ClipMotion::Forward);
    let far = |project: &Project, grip, by| {
        dragged_curve(project.clip(id).unwrap(), grip, shift(by, 1.0), GAP)
    };
    let curve = far(&project, SpeedGrip::Point(0), 500.0);
    assert_eq!(
        curve.points()[0].at.ticks(),
        secs(6.0).ticks() - GAP.ticks()
    );
    let curve = far(&project, SpeedGrip::Point(0), -500.0);
    assert_eq!(curve.points()[0].at, GAP);
    // Переход растёт до соседнего и сжимается до рывка.
    let curve = far(&project, SpeedGrip::Ramp(0, RampSide::After), 500.0);
    assert_eq!(curve.points()[0].ramp.after, secs(1.5));
    let curve = far(&project, SpeedGrip::Ramp(0, RampSide::After), -500.0);
    assert_eq!(curve.points()[0].ramp.after, Time::ZERO);
    // У обрезанного клипа край материала ближе.
    project
        .trim_clip(id, crate::model::project::ClipEdge::Start, secs(3.0))
        .unwrap();
    let used = project.clip(id).unwrap().source_start();
    let curve = far(&project, SpeedGrip::Point(0), -500.0);
    assert_eq!(curve.points()[0].at.ticks(), used.ticks() + GAP.ticks());
}

#[test]
fn a_section_takes_round_speeds_and_holds_on_to_the_normal_one() {
    let (project, id) = clip(ClipMotion::Forward);
    let clip = project.clip(id).unwrap();
    let speed = |section, by| {
        let curve = dragged_curve(clip, SpeedGrip::Section(section), shift(0.0, by), GAP);
        curve.section_speed(section).unwrap()
    };
    assert_eq!(speed(0, 1.0), Speed::NORMAL);
    assert_eq!(speed(0, 1.04), Speed::NORMAL);
    assert_eq!(speed(0, 2.337), times(2.3));
    assert_eq!(speed(0, 0.3456), times(0.35));
    assert_eq!(speed(1, 4.1), Speed::NORMAL);
    assert_eq!(speed(1, 1e-9), times(0.1));
    assert_eq!(speed(2, 1e9), times(10.0));
    // Остальные участки не меняются.
    let curve = dragged_curve(clip, SpeedGrip::Section(1), shift(0.0, 2.0), GAP);
    assert_eq!(curve.first(), clip.speed().first());
    assert_eq!(curve.points()[1], clip.speed().points()[1]);
}

/// Звук, который шёл с картинкой, меняет скорость вместе с ней; отвязанный — нет.
#[test]
fn sound_follows_its_picture_while_they_go_together() {
    let mut project = Project::new(Default::default());
    let video = project.add_track(TrackKind::Video, "V1");
    let audio = project.add_track(TrackKind::Audio, "A1");
    let source = project
        .add_source(MediaSourceSpec::new(
            "clip",
            MediaStreams {
                video: true,
                audio: true,
            },
            secs(10.0),
        ))
        .unwrap();
    let range = TimeRange::new(Time::ZERO, secs(8.0)).unwrap();
    let spec = || ClipSpec::media("clip", source, range, Time::ZERO, Speed::NORMAL);
    let picture = project.add_clip(video, spec()).unwrap();
    let sound = project
        .add_clip(audio, spec().with_stream(MediaKind::Audio))
        .unwrap();
    project.link_clips(&[picture, sound]).unwrap();
    let together =
        |project: &Project, links| paced_together(project, project.clip(picture).unwrap(), links);
    assert_eq!(
        together(&project, LinkPolicy::PreserveLinks),
        [picture, sound]
    );
    assert_eq!(together(&project, LinkPolicy::IgnoreLinks), [picture]);
    project.set_clip_speed(sound, times(2.0).into()).unwrap();
    assert_eq!(together(&project, LinkPolicy::PreserveLinks), [picture]);
}
