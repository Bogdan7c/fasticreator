//! Точки скорости в файле: полный круг, номер версии и отказ от испорченных чисел.
use crate::model::keyframe::{Curve, CurveHandle, Easing};
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::{ClipSpec, Project, Speed, TrackKind};
use crate::model::speed_curve::{
    FrameFill, SoundPitch, SpeedCurve, SpeedPoint, SpeedRamp, SpeedRendering,
};
use crate::model::time::{Time, TimeRange};
use crate::project_file::LoadError;
use crate::project_file::read::decode;
use crate::project_file::schema::{
    FORMAT_VERSION_WITHOUT_LAYERS, FORMAT_VERSION_WITHOUT_TEXT_DESIGN,
};
use crate::project_file::write::encode;
use serde_json::{Value, json};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Один клип с заданным ходом.
fn project(speed: SpeedCurve, rendering: SpeedRendering) -> Project {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Video, "V1");
    let streams = MediaStreams::only(MediaKind::Video);
    let source = project
        .add_source(MediaSourceSpec::new("clip.mp4", streams, secs(10.0)))
        .unwrap();
    let range = TimeRange::new(Time::ZERO, secs(8.0)).unwrap();
    let spec = ClipSpec::media("clip", source, range, Time::ZERO, Speed::NORMAL);
    let clip = project.add_clip(track, spec).unwrap();
    project.set_clip_speed(clip, speed).unwrap();
    project.set_clip_speed_rendering(clip, rendering).unwrap();
    project
}

fn ramped() -> SpeedCurve {
    let point = |at, speed, easing| SpeedPoint {
        at: secs(at),
        speed: Speed::from_multiplier(speed).unwrap(),
        ramp: SpeedRamp {
            before: secs(0.3),
            after: secs(0.7),
            easing,
        },
    };
    let drawn = Easing::Curve(Curve {
        start: CurveHandle::new(0.1, 0.7).unwrap(),
        finish: CurveHandle::new(0.8, 1.2).unwrap(),
    });
    let points = vec![point(2.0, 0.3, drawn), point(5.0, 4.0, Easing::Hold)];
    SpeedCurve::new(Speed::from_multiplier(1.5).unwrap(), points).unwrap()
}

fn file_of(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

fn reopen(file: &Value) -> Result<Project, LoadError> {
    decode(&serde_json::to_vec(file).unwrap())
}

#[test]
fn a_speed_curve_survives_the_file() {
    let rendering = SpeedRendering {
        pitch: SoundPitch::FollowSpeed,
        frames: FrameFill::Blend,
    };
    let before = project(ramped(), rendering);
    let file = file_of(&before);
    assert_eq!(file["version"], FORMAT_VERSION_WITHOUT_TEXT_DESIGN);
    assert!(reopen(&file).unwrap() == before);
}

/// Клип с одной скоростью пишется как раньше: прежние версии программы его откроют.
#[test]
fn one_speed_keeps_the_old_format() {
    let double = Speed::from_multiplier(2.0).unwrap();
    let plain = project(double.into(), SpeedRendering::default());
    let file = file_of(&plain);
    assert_eq!(file["version"], FORMAT_VERSION_WITHOUT_LAYERS);
    let clip = &file["project"]["tracks"][0]["clips"][0];
    assert!(clip.get("speed_points").is_none() && clip.get("speed_rendering").is_none());
    let opened = reopen(&file).unwrap();
    assert!(opened == plain);
    let clip = opened.clips_everywhere().next().unwrap();
    assert_eq!(clip.speed_rendering(), SpeedRendering::default());
}

#[test]
fn broken_points_are_refused() {
    let file = file_of(&project(ramped(), SpeedRendering::default()));
    let points = "/project/tracks/0/clips/0/speed_points";
    let first = file.pointer(points).unwrap()[0].clone();
    for (path, value) in [
        ("/0/at_ticks", json!(-5)),
        ("/0/ramp_before_ticks", json!(-5)),
        ("/0/speed/denominator", json!(0)),
        ("/0/speed/numerator", json!(0)),
        ("/0/speed/numerator", json!(4_000_000_000_u64)),
        ("/1", first),
    ] {
        let mut broken = file.clone();
        *broken.pointer_mut(&format!("{points}{path}")).unwrap() = value;
        assert!(reopen(&broken).is_err(), "{path}");
    }
}
