//! Ход клипа по материалу переживает обрезку, разрез, вставку и стоп-кадр.

use super::*;
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::{
    ClipContent, ClipEdge, ClipFades, ClipSpec, MediaPlace, NewTrackPlace, Speed,
};
use LinkPolicy::PreserveLinks;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Видео со звуком: монтаж с 1-й по 7-ю секунду, материал с 2-й по 8-ю из десяти.
fn talk() -> (Project, ClipId, ClipId) {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let media = project
        .add_source(MediaSourceSpec::new("talk", streams, seconds(10.0)))
        .unwrap();
    let range = TimeRange::new(seconds(1.0), seconds(7.0)).unwrap();
    let spec = ClipSpec::media("talk", media, range, seconds(2.0), Speed::NORMAL);
    let inserted = project
        .insert_media(spec, MediaPlace::NewTrack(NewTrackPlace::Bottom))
        .unwrap();
    (project, inserted.main.clip, inserted.sound.unwrap().clip)
}

/// Что видно в каждый из моментов монтажа.
fn shown(project: &Project, clip: ClipId, moments: &[f64]) -> Vec<f64> {
    let clip = project.clip(clip).unwrap();
    moments
        .iter()
        .map(|at| clip.source_time_at(seconds(*at)).as_secs_f64())
        .collect()
}

fn span(project: &Project, clip: ClipId) -> (f64, f64) {
    let clip = project.clip(clip).unwrap();
    (clip.start().as_secs_f64(), clip.end().as_secs_f64())
}

fn move_to(project: &mut Project, clip: ClipId, at: f64) {
    let track = project
        .tracks()
        .iter()
        .find(|track| track.clip(clip).is_some())
        .unwrap()
        .id();
    project.move_clip(clip, track, seconds(at)).unwrap();
}

#[test]
fn reversing_keeps_the_place_and_the_material_of_both_parts() {
    let (mut project, video, sound) = talk();
    project
        .set_clips_reversed(&[video], true, PreserveLinks)
        .unwrap();
    for clip in [video, sound] {
        assert_eq!(span(&project, clip), (1.0, 7.0));
        assert_eq!(shown(&project, clip, &[1.0, 2.0, 7.0]), [8.0, 7.0, 2.0]);
        let material = project.clip(clip).unwrap().source_range();
        assert_eq!(
            (material.start(), material.end()),
            (seconds(2.0), seconds(8.0))
        );
    }
    assert_eq!(
        project.set_clips_reversed(&[video], true, PreserveLinks),
        Ok(EditOutcome::Unchanged)
    );
    project
        .set_clips_reversed(&[video], false, PreserveLinks)
        .unwrap();
    assert_eq!(shown(&project, sound, &[1.0, 7.0]), [2.0, 8.0]);
}

#[test]
fn trimming_and_splitting_a_reversed_clip_do_not_move_its_frames() {
    let (mut project, video, _) = talk();
    project
        .set_clips_reversed(&[video], true, PreserveLinks)
        .unwrap();
    let moments = [2.0, 3.0, 4.5];
    let before = shown(&project, video, &moments);
    project
        .trim_clip(video, ClipEdge::Start, seconds(2.0))
        .unwrap();
    project
        .trim_clip(video, ClipEdge::End, seconds(6.0))
        .unwrap();
    assert_eq!(shown(&project, video, &moments), before);
    // Слева у обратного клипа продолжение материала, справа — его начало.
    assert_eq!(
        project.trim_clip(video, ClipEdge::End, seconds(9.5)),
        Err(ClipOpError::NegativeSourceStart)
    );
    let right = project.split_clip(video, seconds(4.0)).unwrap();
    assert_eq!(shown(&project, video, &[3.0]), [before[1]]);
    assert_eq!(shown(&project, right, &[4.5]), [before[2]]);
}

#[test]
fn reversed_clip_cannot_be_stretched_past_the_end_of_the_file() {
    let (mut project, video, _) = talk();
    project
        .set_clips_reversed(&[video], true, PreserveLinks)
        .unwrap();
    let right = project.split_clip(video, seconds(4.0)).unwrap();
    move_to(&mut project, right, 10.0);
    // До конца файла осталось две секунды материала, а до нуля монтажа — одна.
    project
        .trim_clip(video, ClipEdge::Start, Time::ZERO)
        .unwrap();
    assert_eq!(shown(&project, video, &[0.0]), [9.0]);
    assert_eq!(
        project.trim_clip(right, ClipEdge::Start, seconds(4.0)),
        Err(ClipOpError::SourceRangeExceedsMedia)
    );
}

#[test]
fn freeze_frame_pushes_the_rest_and_holds_one_picture() {
    let (mut project, video, sound) = talk();
    project
        .set_clip_fades(video, ClipFades::new(seconds(1.0), seconds(1.0)))
        .unwrap();
    let frozen = project
        .freeze_frame(video, seconds(3.0), seconds(2.0), PreserveLinks)
        .unwrap();
    assert_eq!(span(&project, video), (1.0, 3.0));
    assert_eq!(span(&project, sound), (1.0, 3.0));
    assert_eq!(span(&project, frozen), (3.0, 5.0));
    assert_eq!(shown(&project, frozen, &[3.0, 4.9]), [4.0, 4.0]);
    let still = project.clip(frozen).unwrap();
    assert_eq!(still.motion(), ClipMotion::Hold);
    assert_eq!(still.fades(), ClipFades::default());
    for track in project.tracks() {
        let last = track.clips().last().unwrap();
        assert_eq!(span(&project, last.id()), (5.0, 9.0));
        assert_eq!(shown(&project, last.id(), &[5.0]), [4.0]);
    }
    // Стоп-кадр тянется дальше, чем хватило бы материала.
    move_to(&mut project, frozen, 50.0);
    project
        .trim_clip(frozen, ClipEdge::End, seconds(90.0))
        .unwrap();
    assert_eq!(shown(&project, frozen, &[89.0]), [4.0]);
    // Ни скорость, ни направление его не меняют.
    project
        .set_clip_speed(frozen, Speed::from_multiplier(2.0).unwrap().into())
        .unwrap();
    project
        .set_clips_reversed(&[frozen], true, PreserveLinks)
        .unwrap();
    assert_eq!(span(&project, frozen), (50.0, 90.0));
    assert_eq!(project.clip(frozen).unwrap().motion(), ClipMotion::Hold);
}

#[test]
fn freezing_at_the_very_start_adds_no_empty_clip() {
    let (mut project, video, sound) = talk();
    let frozen = project
        .freeze_frame(video, seconds(1.0), seconds(2.0), PreserveLinks)
        .unwrap();
    assert_eq!(span(&project, frozen), (1.0, 3.0));
    assert_eq!(span(&project, video), (3.0, 9.0));
    assert_eq!(span(&project, sound), (3.0, 9.0));
    let refused = project.freeze_frame(sound, seconds(4.0), seconds(2.0), PreserveLinks);
    assert_eq!(refused, Err(ClipOpError::EffectUnsupportedForClip));
    let outside = project.freeze_frame(video, seconds(1.5), seconds(2.0), PreserveLinks);
    assert_eq!(outside, Err(ClipOpError::SplitPointOutsideClip));
}

#[test]
fn still_image_is_a_freeze_frame_of_any_length() {
    let mut project = Project::new(Default::default());
    let photo = MediaSourceSpec::new(
        "photo.png",
        MediaStreams {
            video: true,
            audio: false,
        },
        seconds(5.0),
    );
    let media = project.add_source(photo.into_still_image()).unwrap();
    let range = TimeRange::new(Time::ZERO, seconds(5.0)).unwrap();
    let spec = ClipSpec::media("photo.png", media, range, Time::ZERO, Speed::NORMAL);
    let clip = project
        .insert_media(spec, MediaPlace::NewTrack(NewTrackPlace::Bottom))
        .unwrap()
        .main
        .clip;
    project
        .trim_clip(clip, ClipEdge::End, seconds(60.0))
        .unwrap();
    assert_eq!(span(&project, clip), (0.0, 60.0));
    assert_eq!(shown(&project, clip, &[59.0]), [0.0]);
    let content = project.clip(clip).unwrap().content();
    assert_eq!(*content, ClipContent::Media(media));
}
