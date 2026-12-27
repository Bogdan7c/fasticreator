use super::*;
use crate::{
    editor::EditorCommand,
    model::{
        ids::ClipId,
        keyframe::EasingPreset,
        media::MediaKind,
        project::{ClipSpec, Project, Speed, TrackKind},
        settings::ProjectSettings,
        time::TimeRange,
    },
    test_support::Viewer,
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn db(value: f64) -> Volume {
    Volume::from_db(value)
}

/// Клип в десять секунд, кадр — одна десятая.
const fn limits() -> (Time, Time) {
    (
        Time::from_ticks(crate::model::time::TICKS_PER_SECOND * 10),
        Time::from_ticks(crate::model::time::TICKS_PER_SECOND / 10),
    )
}

fn keyed(points: &[(f64, f64)]) -> VolumeLine {
    points
        .iter()
        .fold(VolumeLine::Level(Volume::UNITY), |line, (at, level)| {
            let VolumeLine::Keys(mut track) = with_point_at(&line, seconds(*at)).unwrap() else {
                unreachable!("точка всегда делает линию составной")
            };
            track.upsert(seconds(*at), db(*level).percent()).unwrap();
            VolumeLine::Keys(track)
        })
}

fn levels(line: &VolumeLine) -> Vec<(f64, f64)> {
    let tenths = |value: f64| (value * 10.0).round() / 10.0;
    line.keys()
        .iter()
        .map(|key| {
            let level = Volume::from_percent(key.value).db();
            (tenths(key.at.as_secs_f64()), tenths(level))
        })
        .collect()
}

fn travel(from: f64, to: f64) -> f32 {
    volume_scale::share_of(db(to)) - volume_scale::share_of(db(from))
}

fn shift(time: f64, travel: f32) -> VolumeShift {
    VolumeShift {
        time: seconds(time),
        travel,
    }
}

#[test]
fn a_plain_clip_changes_its_only_level() {
    let line = VolumeLine::Level(Volume::UNITY);
    let quieter = dragged_line(
        &line,
        VolumeGrip::Section(0),
        shift(3.0, travel(0.0, -9.0)),
        limits(),
    );
    assert_eq!(quieter, VolumeLine::Level(db(-9.0)));
    let back = dragged_line(&line, VolumeGrip::Section(0), shift(1.0, 0.0), limits());
    assert_eq!(back, line);
}

/// Точка, которая осталась от разреза, стоит между сотыми долями децибела. Линию увели и вернули или сдвинули вбок —
/// громкость прежняя, а не округлённая.
#[test]
fn a_level_between_the_steps_is_kept() {
    const LEVEL: f32 = 92.56462;
    let track =
        [0.0, 4.0]
            .map(seconds)
            .into_iter()
            .fold(KeyframeTrack::default(), |mut track, at| {
                track.upsert(at, LEVEL).unwrap();
                track
            });
    let line = VolumeLine::Keys(track);
    for grip in [VolumeGrip::Section(1), VolumeGrip::Point(0)] {
        assert_eq!(dragged_line(&line, grip, shift(0.0, 0.0), limits()), line);
    }
    let aside = dragged_line(&line, VolumeGrip::Point(1), shift(2.0, 0.0), limits());
    let kept: Vec<f32> = aside.keys().iter().map(|key| key.value).collect();
    assert_eq!(kept, [LEVEL; 2]);
    assert_eq!(aside.keys()[1].at, seconds(6.0));
}

#[test]
fn a_section_lifts_the_points_on_both_of_its_sides() {
    let line = keyed(&[(2.0, 0.0), (4.0, 0.0), (6.0, 0.0)]);
    let down = shift(0.0, travel(0.0, -12.0));
    let drag = |section| dragged_line(&line, VolumeGrip::Section(section), down, limits());
    let middle = [(2.0, 0.0), (4.0, -12.0), (6.0, -12.0)];
    assert_eq!(levels(&drag(2)), middle);
    assert_eq!(levels(&drag(0)), [(2.0, -12.0), (4.0, 0.0), (6.0, 0.0)]);
    assert_eq!(levels(&drag(3)), [(2.0, 0.0), (4.0, 0.0), (6.0, -12.0)]);
}

#[test]
fn a_point_moves_both_ways_but_never_past_its_neighbours() {
    let line = keyed(&[(2.0, 0.0), (4.0, 0.0), (6.0, 0.0)]);
    let drag = |time, to| {
        let shift = shift(time, travel(0.0, to));
        levels(&dragged_line(&line, VolumeGrip::Point(1), shift, limits()))
    };
    assert_eq!(drag(1.0, -6.0), [(2.0, 0.0), (5.0, -6.0), (6.0, 0.0)]);
    assert_eq!(drag(50.0, 0.0), [(2.0, 0.0), (5.9, 0.0), (6.0, 0.0)]);
    let last = dragged_line(&line, VolumeGrip::Point(2), shift(50.0, 0.0), limits());
    assert_eq!(levels(&last)[2].0, 10.0, "крайняя точка доходит до края");
}

#[test]
fn a_new_point_is_silent_and_the_last_one_leaves_its_level() {
    let line = keyed(&[(2.0, -20.0), (6.0, 0.0)]);
    let middle = seconds(4.0);
    let denser = with_point_at(&line, middle).unwrap();
    assert_eq!(denser.keys().len(), 3);
    for at in [1.0, 2.5, 3.9, 5.0, 8.0] {
        assert_eq!(denser.at(seconds(at)), line.at(seconds(at)));
    }
    assert_eq!(with_point_at(&denser, middle), None);
    let single = without_point(&line, 1);
    assert_eq!(levels(&single), [(2.0, -20.0)]);
    let VolumeLine::Level(level) = without_point(&single, 0) else {
        panic!("без точек громкость одна на весь клип")
    };
    assert!((level.db() + 20.0).abs() < 0.02);
    assert_eq!(without_point(&line, 9), line);
}

/// Песня в десять секунд с этой линией громкости.
fn song(line: &VolumeLine) -> (Viewer, ClipId) {
    let mut project = Project::new(ProjectSettings::default());
    let ten = limits().0;
    let media = project
        .add_media_source("song.wav", MediaKind::Audio, ten)
        .unwrap();
    let track = project.add_track(TrackKind::Audio, "A1");
    let whole = TimeRange::new(Time::ZERO, ten).unwrap();
    let spec = ClipSpec::media("song.wav", media, whole, Time::ZERO, Speed::NORMAL)
        .with_stream(MediaKind::Audio);
    let clip = project.add_clip(track, spec).unwrap();
    let mut viewer = Viewer::new(project);
    let plain = viewer.document().clip(clip).unwrap().volume_line();
    play(&mut viewer, clip, &plain, line);
    (viewer, clip)
}

fn play(viewer: &mut Viewer, clip: ClipId, before: &VolumeLine, after: &VolumeLine) {
    let commands = commands_for_line(clip, before, after);
    viewer.apply(EditorCommand::Group(commands)).unwrap();
}

fn heard(viewer: &Viewer, clip: ClipId) -> VolumeLine {
    viewer.document().clip(clip).unwrap().volume_line()
}

/// Что бы рука ни сделала с линией, документ получает ровно то, что показано под рукой.
#[test]
fn commands_make_the_very_line_the_hand_has_drawn() {
    let level = VolumeLine::Level(db(-3.0));
    let single = keyed(&[(5.0, -6.0)]);
    let several = keyed(&[(2.0, -20.0), (4.0, 0.0), (6.0, -3.0)]);
    let pull = shift(0.7, travel(0.0, -9.0));
    for line in [&level, &single, &several] {
        let points = line.keys().len();
        let mut drawn = vec![VolumeLine::Level(Volume::UNITY)];
        let sections = (0..=points).map(VolumeGrip::Section);
        let grips = sections.chain((0..points).map(VolumeGrip::Point));
        drawn.extend(grips.map(|grip| dragged_line(line, grip, pull, limits())));
        drawn.extend((0..points).map(|point| without_point(line, point)));
        drawn.extend(with_point_at(line, seconds(3.0)));
        for wanted in drawn {
            let (mut viewer, clip) = song(line);
            assert_eq!(heard(&viewer, clip), *line);
            play(&mut viewer, clip, line, &wanted);
            assert_eq!(heard(&viewer, clip), wanted);
        }
    }
}

/// Одну точку тянут, а соседнюю тем временем поправили в другом месте. Плавность тоже остаётся.
#[test]
fn a_dragged_point_leaves_the_rest_of_the_line_alone() {
    let line = keyed(&[(2.0, 0.0), (4.0, 0.0), (6.0, 0.0)]);
    let (mut viewer, clip) = song(&line);
    let parameter = KeyframeParameter::Style(StyleParameter::Volume);
    let soft = EasingPreset::SmoothBoth.easing();
    viewer
        .apply(EditorCommand::SetClipKeyframeEasing {
            clip,
            parameter,
            at: seconds(2.0),
            easing: soft,
        })
        .unwrap();
    let before = heard(&viewer, clip);
    let wanted = dragged_line(&before, VolumeGrip::Point(1), shift(0.5, 0.0), limits());
    viewer
        .apply(EditorCommand::SetClipKeyframe {
            clip,
            parameter,
            at: seconds(6.0),
            value: db(-12.0).percent().into(),
        })
        .unwrap();
    play(&mut viewer, clip, &before, &wanted);
    let VolumeLine::Keys(track) = heard(&viewer, clip) else {
        panic!("точки пропали")
    };
    let line = VolumeLine::Keys(track.clone());
    assert_eq!(levels(&line), [(2.0, 0.0), (4.5, 0.0), (6.0, -12.0)]);
    assert_eq!(track.keys()[0].easing, soft);
}
