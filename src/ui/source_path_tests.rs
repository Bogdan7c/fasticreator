use super::*;
use crate::model::{
    ids::ClipId,
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    project::{ClipSpec, LinkPolicy, Project, Speed, TrackKind},
    speed_curve::{Focus, SpeedPreset},
    time::TimeRange,
};
use crate::test_support::DirectEdits;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn ramped(start: f64, backward: bool) -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Video, "V1");
    let streams = MediaStreams::only(MediaKind::Video);
    let source = project
        .add_source(MediaSourceSpec::new("clip", streams, secs(20.0)))
        .unwrap();
    let range = TimeRange::new(secs(start), secs(start + 10.0)).unwrap();
    let spec = ClipSpec::media("clip", source, range, secs(3.0), Speed::NORMAL);
    let clip = project.add_clip(track, spec).unwrap();
    project
        .set_clips_reversed(&[clip], backward, LinkPolicy::IgnoreLinks)
        .unwrap();
    let material = project.clip(clip).unwrap().source_range();
    let curve = SpeedPreset::SpeedRamp.curve(
        material,
        project.clip(clip).unwrap().motion(),
        Focus::At(0.4),
    );
    project.set_clip_speed(clip, curve).unwrap();
    (project, clip)
}

/// Волна и кадры под каждой точкой клипа — те, что там прозвучат и покажутся.
#[test]
fn the_picture_under_a_point_is_what_plays_there() {
    for backward in [false, true] {
        let (project, clip) = ramped(2.0, backward);
        let clip = project.clip(clip).unwrap();
        let path = SourcePath::of_clip(clip);
        for step in 0..=200 {
            let share = f64::from(step) / 200.0;
            let at = secs(clip.start().as_secs_f64() + clip.duration().as_secs_f64() * share);
            let gap = path.at(share) - clip.source_time_at(at).as_secs_f64();
            assert!(gap.abs() < 1e-4, "{backward} {share}: {gap}");
            assert!((path.share_of(path.at(share)) - share).abs() < 1e-6);
        }
    }
}

/// То же сквозь составной клип, когда кривая и внутри, и снаружи.
#[test]
fn nested_curves_are_followed_through() {
    for (outside, inside) in [(false, false), (true, false), (false, true), (true, true)] {
        // Наружный клип показывает содержимое с нулевой секунды по десятую.
        let (outer, outer_id) = ramped(0.0, outside);
        let (inner, inner_id) = ramped(6.0, inside);
        let (outer, inner) = (outer.clip(outer_id).unwrap(), inner.clip(inner_id).unwrap());
        let (left, right, path) = SourcePath::of_clip(outer).through(inner);
        for step in 0..=100 {
            let share = f64::from(step) / 100.0;
            let whole = left + (right - left) * share;
            let ticks = (outer.duration().ticks() as f64 * whole).round() as i64;
            let within = outer.source_time_at(Time::from_ticks(outer.start().ticks() + ticks));
            let expected = inner.source_time_at(within).as_secs_f64();
            let gap = path.at(share) - expected;
            assert!(gap.abs() < 1e-3, "{outside} {inside} {share}: {gap}");
        }
    }
}
