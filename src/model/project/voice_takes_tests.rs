use super::*;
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
    let older = project.voice_takes(is_take);
    let placed = project.insert_voice_take(media, place, &older).unwrap();
    let track = project.track(placed.main.track).unwrap();
    track.clip(placed.main.clip).unwrap().clone()
}

/// Дубли как `(начало, конец, включён)` по дорожкам.
fn takes(project: &Project) -> Vec<Vec<(f64, f64, bool)>> {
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
    assert_eq!(takes(&project), [[(2.0, 6.0, true), (8.0, 9.0, true)]]);
}

#[test]
fn a_retake_silences_only_what_it_covers() {
    let mut project = Project::new(Default::default());
    record(&mut project, 0.0, 10.0);
    record(&mut project, 4.0, 6.0);
    let old = vec![(0.0, 4.0, true), (4.0, 6.0, false), (6.0, 10.0, true)];
    assert_eq!(takes(&project), [old.clone(), vec![(4.0, 6.0, true)]]);
    // Третий дубль накрывает край второго: оба прежних молчат под ним.
    record(&mut project, 5.0, 8.0);
    let row = |index: usize| takes(&project)[index].clone();
    assert_eq!(row(1), [(4.0, 5.0, true), (5.0, 6.0, false)]);
    assert_eq!(row(2), [(5.0, 8.0, true)]);
    let silent: f64 = row(0).iter().filter(|c| !c.2).map(|c| c.1 - c.0).sum();
    assert_eq!(silent, 4.0, "первый дубль молчит с четвёртой по восьмую");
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
    assert_eq!(takes(&project), [[(0.0, 2.0, true)], [(3.0, 4.0, true)]]);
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
    assert_eq!(takes(&project), [[(0.0, 3.0, true)], [(5.0, 8.0, true)]]);

    let voice = project.tracks()[1].id();
    project
        .set_track_state(voice, TrackState::Lock(true))
        .unwrap();
    record(&mut project, 5.0, 8.0);
    let expected = [[(0.0, 3.0, true)], [(5.0, 8.0, true)], [(5.0, 8.0, true)]];
    assert_eq!(takes(&project), expected);
}
