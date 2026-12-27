//! Приёмка поиска интервалов через реальные монтажные команды владельца документа.

use super::*;
use crate::model::ids::{ClipId, TrackId};
use crate::model::knowledge::Knowledge;
use crate::model::media::MediaKind;
use crate::model::project::{
    ClipEdge, ClipOpError, ClipSpec, EditOutcome, Project, Speed, TrackKind,
};
use crate::model::settings::ProjectSettings;
use crate::model::time::TimeRange;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn overlapping_project() -> (Project, TrackId, ClipId) {
    let mut project = Project::new(ProjectSettings::default());
    let overlay = project.add_track(TrackKind::Video, "Overlay");
    project.add_track(TrackKind::Video, "Main");
    let source = project
        .add_media_source("long.mp4", MediaKind::Video, seconds(100.0))
        .unwrap();
    let mut long = None;
    for (start, end) in [(0.0, 100.0), (1.0, 2.0), (3.0, 4.0)] {
        let clip = project
            .add_clip(
                overlay,
                ClipSpec::media(
                    "Clip",
                    source,
                    TimeRange::new(seconds(start), seconds(end)).unwrap(),
                    Time::ZERO,
                    Speed::NORMAL,
                ),
            )
            .unwrap();
        long.get_or_insert(clip);
    }
    (project, overlay, long.unwrap())
}

fn found(project: &Project, track: TrackId, first: f64, last: f64) -> Vec<ClipId> {
    let track = project.track(track).unwrap();
    track
        .clip_indices_in_window(seconds(first), seconds(last))
        .map(|index| track.clips()[index].id())
        .collect()
}

#[test]
fn empty_and_reversed_windows_do_not_change_the_document() {
    let mut project = Project::new(ProjectSettings::default());
    let track = project.add_track(TrackKind::Video, "Empty");
    let snapshot = project.clone();
    assert!(found(&project, track, 0.0, 1.0).is_empty());
    assert!(found(&project, track, 2.0, 1.0).is_empty());
    assert_eq!(project, snapshot);

    let (project, track, _) = overlapping_project();
    assert!(found(&project, track, 2.0, 1.0).is_empty());
}

#[test]
fn overlapping_search_preserves_order_edges_and_document_equality() {
    let (project, track, long) = overlapping_project();
    let snapshot = project.clone();
    assert_eq!(found(&project, track, 10.0, 11.0), vec![long]);
    let clips = project.track(track).unwrap().clips();
    assert_eq!(
        found(&project, track, 2.0, 3.0),
        clips.iter().map(Clip::id).collect::<Vec<_>>()
    );
    assert!(found(&project, track, 101.0, 102.0).is_empty());
    // Построение производного индекса не создаёт документную правку или Dirty.
    assert_eq!(project, snapshot);
}

#[test]
fn search_follows_trim_speed_move_insert_and_delete() {
    let (mut project, track, long) = overlapping_project();
    let destination = project.tracks()[1].id();
    assert_eq!(found(&project, track, 10.0, 11.0), vec![long]);
    let snapshot = project.clone();
    // Отказ и no-op не меняют документ или результат уже построенного индекса.
    assert_eq!(
        project.trim_clip(long, ClipEdge::Start, seconds(-1.0)),
        Err(ClipOpError::NegativeTimelineStart)
    );
    assert_eq!(
        project.set_clip_speed(long, Speed::NORMAL.into()),
        Ok(EditOutcome::Unchanged)
    );
    assert_eq!(project, snapshot);
    assert_eq!(found(&project, track, 10.0, 11.0), vec![long]);

    project
        .trim_clip(long, ClipEdge::Start, seconds(12.0))
        .unwrap();
    assert!(found(&project, track, 10.0, 11.0).is_empty());
    // Снимок разделял старый готовый индекс, но геометрия его клипов не менялась.
    assert_eq!(found(&snapshot, track, 10.0, 11.0), vec![long]);
    project
        .trim_clip(long, ClipEdge::End, seconds(20.0))
        .unwrap();
    assert_eq!(found(&project, track, 17.0, 18.0), vec![long]);
    project
        .set_clip_speed(long, Speed::from_multiplier(2.0).unwrap().into())
        .unwrap();
    assert!(found(&project, track, 17.0, 18.0).is_empty());
    project.move_clip(long, destination, seconds(10.0)).unwrap();
    assert!(found(&project, track, 13.0, 14.0).is_empty());
    assert_eq!(found(&project, destination, 13.0, 14.0), vec![long]);
    project.delete_clip(long, &Knowledge::default()).unwrap();
    assert!(found(&project, destination, 13.0, 14.0).is_empty());

    let source = project.media_sources()[0].id();
    let inserted = project
        .add_clip(
            destination,
            ClipSpec::media(
                "New",
                source,
                TimeRange::new(seconds(13.0), seconds(14.0)).unwrap(),
                Time::ZERO,
                Speed::NORMAL,
            ),
        )
        .unwrap();
    assert_eq!(found(&project, destination, 13.0, 14.0), vec![inserted]);
}

#[test]
fn split_and_left_trim_preserve_order_with_overlapping_neighbours() {
    let (mut project, track, long) = overlapping_project();
    // Обе правки могут переместить начало относительно перекрывающих коротких клипов.
    let _ = found(&project, track, 10.0, 11.0);
    project
        .trim_clip(long, ClipEdge::Start, seconds(2.5))
        .unwrap();
    let right = project.split_clip(long, seconds(10.0)).unwrap();
    let clips = project.track(track).unwrap().clips();
    assert!(
        clips
            .windows(2)
            .all(|pair| pair[0].start() <= pair[1].start())
    );
    assert_eq!(found(&project, track, 11.0, 12.0), vec![right]);
    assert_eq!(found(&project, track, 5.0, 6.0), vec![long]);
}
