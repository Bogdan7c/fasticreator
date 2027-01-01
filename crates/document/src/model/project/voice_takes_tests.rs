use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::Clip;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(from: f64, to: f64) -> TimeRange {
    TimeRange::new(seconds(from), seconds(to)).unwrap()
}

fn is_take(path: &str) -> bool {
    path.starts_with("/voice/")
}

fn record(project: &mut Project, from: f64, to: f64) -> Clip {
    let older = project.voice_takes(is_take);
    let takes = OtherTakes {
        older,
        ..OtherTakes::default()
    };
    record_among(project, from, to, &takes)
}

fn record_among(project: &mut Project, from: f64, to: f64, takes: &OtherTakes) -> Clip {
    let count = project.voice_takes(is_take).len();
    let name = format!("Voice {count}");
    let streams = MediaStreams::only(MediaKind::Audio);
    let source = MediaSourceSpec::new(&name, streams, seconds(60.0))
        .with_path(&format!("/voice/{name}.wav"));
    let media = project.add_source(source).unwrap();
    let place = TakePlace {
        timeline: range(from, to),
        source_start: seconds(3.0),
    };
    let placed = project.insert_voice_take(media, place, takes).unwrap();
    let track = project.track(placed.main.track).unwrap();
    track.clip(placed.main.clip).unwrap().clone()
}

/// Дубли как `(начало, конец, включён)` по дорожкам.
fn takes_by_track(project: &Project) -> Vec<Vec<(f64, f64, bool)>> {
    let row = |track: &Track| {
        let clips = track.clips().iter();
        clips
            .map(|clip| {
                let (start, end) = (clip.start().as_secs_f64(), clip.end().as_secs_f64());
                (start, end, clip.enabled())
            })
            .collect()
    };
    project.tracks().iter().map(row).collect()
}

#[test]
fn a_take_gets_its_own_voice_track_and_keeps_the_hidden_beginning() {
    let mut project = Project::new(Default::default());
    let clip = record(&mut project, 2.0, 6.0);
    assert_eq!(clip.source_start(), seconds(3.0));
    let track = &project.tracks()[0];
    assert_eq!(track.kind(), TrackKind::Audio);
    assert_eq!(track.mix().role, RoleChoice::Chosen(SoundRole::Voice));
    // Следующая реплика встаёт рядом, а не на новую дорожку.
    record(&mut project, 8.0, 9.0);
    assert_eq!(
        takes_by_track(&project),
        [[(2.0, 6.0, true), (8.0, 9.0, true)]]
    );
}

#[test]
fn a_retake_silences_only_what_it_covers() {
    let mut project = Project::new(Default::default());
    record(&mut project, 0.0, 10.0);
    record(&mut project, 4.0, 6.0);
    let old = vec![(0.0, 4.0, true), (4.0, 6.0, false), (6.0, 10.0, true)];
    assert_eq!(
        takes_by_track(&project),
        [old.clone(), vec![(4.0, 6.0, true)]]
    );
    // Третий дубль накрывает край второго: оба прежних молчат под ним.
    record(&mut project, 5.0, 8.0);
    let row = |index: usize| takes_by_track(&project)[index].clone();
    assert_eq!(row(1), [(4.0, 5.0, true), (5.0, 6.0, false)]);
    assert_eq!(row(2), [(5.0, 8.0, true)]);
    let silent: f64 = row(0).iter().filter(|c| !c.2).map(|c| c.1 - c.0).sum();
    assert_eq!(silent, 4.0, "первый дубль молчит с четвёртой по восьмую");
}

/// Дубли встали не по порядку. Молчат они так же, как если бы встали по порядку: сказанный позже слышен весь, а прежний — вокруг него.
#[test]
fn a_take_that_comes_late_is_silent_under_the_newer_ones() {
    let mut project = Project::new(Default::default());
    record(&mut project, 2.0, 3.0);
    record(&mut project, 5.0, 6.0);
    record(&mut project, 7.0, 8.0);
    let newer = project.voice_takes(is_take);
    // Последний человек выключил сам: под ним прежний слышен.
    let off = [newer[2]];
    project
        .set_clips_enabled(&off, false, LinkPolicy::IgnoreLinks)
        .unwrap();
    let takes = OtherTakes {
        older: Vec::new(),
        newer,
    };
    record_among(&mut project, 1.0, 9.0, &takes);
    let late = [
        (1.0, 2.0, true),
        (2.0, 3.0, false),
        (3.0, 5.0, true),
        (5.0, 6.0, false),
        (6.0, 9.0, true),
    ];
    let known = [(2.0, 3.0, true), (5.0, 6.0, true), (7.0, 8.0, false)];
    assert_eq!(takes_by_track(&project), [known.to_vec(), late.to_vec()]);
}

#[test]
fn a_track_shared_with_music_is_not_a_voice_track() {
    let mut project = Project::new(Default::default());
    record(&mut project, 0.0, 2.0);
    let shared = project.tracks()[0].id();
    let streams = MediaStreams::only(MediaKind::Audio);
    let song = MediaSourceSpec::new("song", streams, seconds(60.0)).with_path("/song.mp3");
    let song = project.add_source(song).unwrap();
    let (stream, at) = (MediaKind::Audio, range(10.0, 20.0));
    let spec = ClipSpec::media_stream("song", song, stream, at, Time::ZERO, Speed::NORMAL);
    project
        .insert_media(spec, MediaPlace::Track(shared))
        .unwrap();
    record(&mut project, 4.0, 6.0);
    assert_eq!(takes_by_track(&project)[1], [(4.0, 6.0, true)]);
}

#[test]
fn a_take_is_heard_even_when_another_track_is_soloed() {
    let mut project = Project::new(Default::default());
    record(&mut project, 0.0, 2.0);
    let solo = project.tracks()[0].id();
    let state = TrackState::Solo(true);
    project.set_track_state(solo, state).unwrap();
    record(&mut project, 1.0, 3.0);
    let tracks = project.tracks();
    assert!(
        tracks
            .iter()
            .all(|track| !project.is_silenced(track, tracks))
    );
}

#[test]
fn takes_out_of_reach_are_found_inside_compounds_and_on_locked_tracks() {
    let mut project = Project::new(Default::default());
    let take = record(&mut project, 0.0, 4.0);
    let sounds =
        |project: &Project, from, to| project.keeps_voice_takes_sounding(range(from, to), is_take);
    // Обычный дубль выключится сам: предупреждать не о чем.
    assert!(!sounds(&project, 1.0, 2.0));
    let mut locked = project.clone();
    let voice = locked.tracks()[0].id();
    locked
        .set_track_state(voice, TrackState::Lock(true))
        .unwrap();
    assert!(sounds(&locked, 1.0, 2.0) && !sounds(&locked, 5.0, 6.0));
    project
        .fold_into_compound(&[take.id()], LinkPolicy::IgnoreLinks, &Knowledge::default())
        .unwrap();
    assert!(sounds(&project, 1.0, 2.0) && !sounds(&project, 5.0, 6.0));
}

#[test]
fn a_muted_track_does_not_swallow_the_take() {
    let mut project = Project::new(Default::default());
    record(&mut project, 0.0, 2.0);
    let voice = project.tracks()[0].id();
    project
        .set_track_state(voice, TrackState::Muted(true))
        .unwrap();
    record(&mut project, 3.0, 4.0);
    assert_eq!(
        takes_by_track(&project),
        [[(0.0, 2.0, true)], [(3.0, 4.0, true)]]
    );
}

#[test]
fn voice_never_lands_on_a_music_track_and_locked_takes_stay() {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams::only(MediaKind::Audio);
    let song = MediaSourceSpec::new("song.mp3", streams, seconds(60.0)).with_path("/song.mp3");
    let song = project.add_source(song).unwrap();
    let (stream, at) = (MediaKind::Audio, range(0.0, 3.0));
    let spec = ClipSpec::media_stream("song", song, stream, at, Time::ZERO, Speed::NORMAL);
    let bottom = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    project.insert_media(spec, bottom).unwrap();
    record(&mut project, 5.0, 8.0);
    assert_eq!(
        takes_by_track(&project),
        [[(0.0, 3.0, true)], [(5.0, 8.0, true)]]
    );

    let voice = project.tracks()[1].id();
    project
        .set_track_state(voice, TrackState::Lock(true))
        .unwrap();
    record(&mut project, 5.0, 8.0);
    let expected = [[(0.0, 3.0, true)], [(5.0, 8.0, true)], [(5.0, 8.0, true)]];
    assert_eq!(takes_by_track(&project), expected);
}
