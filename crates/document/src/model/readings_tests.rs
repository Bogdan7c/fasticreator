#![allow(clippy::unwrap_used)]
//! Готовое чтение отдают снова, пока не сменилось то, из чего оно сделано.
use super::*;
use crate::model::{
    ear::HeardSounds,
    fixtures::{Fixture, FixtureId},
    project::FrameEdit,
    settings::FrameAspectPreset,
    time::Time,
};

fn project_with_a_format() -> (Project, Place) {
    let mut project = Fixture::load(FixtureId::MixedMedia).into_project();
    let add = FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: String::new(),
    };
    project.edit_formats(add).unwrap();
    let format = project.formats().iter().next().unwrap().id();
    let place = Place {
        format: Some(format),
        ..Place::MAIN
    };
    (project, place)
}

/// Раскладку чужого формата считают один раз, сколько бы её ни спрашивали.
#[test]
fn a_reading_is_made_once() {
    let (project, vertical) = project_with_a_format();
    let nothing = Knowledge::default();
    let mut readings = Readings::default();
    let first = readings.read(&project, vertical, &nothing).unwrap();
    let main = readings.read(&project, Place::MAIN, &nothing).unwrap();
    assert_ne!(first.settings().frame_size(), main.settings().frame_size());
    assert_eq!(main.place(), Place::MAIN);
    // Другой снимок того же документа в памяти — то же самое чтение.
    let again = readings.read(&project.clone(), vertical, &nothing).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
}

/// Пока рука ведёт клип, показанное меняется каждый кадр, а то, от чего считают перетаскивание, читают один раз.
#[test]
fn the_base_of_a_drag_is_read_once() {
    let (base, vertical) = project_with_a_format();
    let nothing = Knowledge::default();
    let mut readings = Readings::default();
    let known = readings.read(&base, vertical, &nothing).unwrap();
    for ticks in 1..4 {
        let mut shown = base.clone();
        shown.add_marker(Time::from_ticks(ticks)).unwrap();
        let shown = readings.read(&shown, vertical, &nothing).unwrap();
        assert_eq!(shown.markers().len(), known.markers().len() + 1);
        let again = readings.read(&base, vertical, &nothing).unwrap();
        assert!(Arc::ptr_eq(&known, &again), "кадр {ticks}");
    }
}

/// Правка и новый звук делают чтение другим, а тела и пути камеры — нет: их читают вместе с документом.
#[test]
fn a_reading_follows_the_document_and_the_sound() {
    let (mut project, vertical) = project_with_a_format();
    let nothing = Knowledge::default();
    let mut readings = Readings::default();
    let first = readings.read(&project, vertical, &nothing).unwrap();
    let landed = nothing.with_bodies(&project, None);
    let same = readings.read(&project, vertical, &landed).unwrap();
    assert!(Arc::ptr_eq(&first, &same));

    let file = project.media_sources()[0].content_key();
    let heard = nothing.with_heard(HeardSounds::default().with(file, None));
    let louder = readings.read(&project, vertical, &heard).unwrap();
    assert!(!Arc::ptr_eq(&first, &louder));

    project.add_marker(Time::ZERO).unwrap();
    let edited = readings.read(&project, vertical, &nothing).unwrap();
    assert_eq!(edited.markers().len(), first.markers().len() + 1);
}

/// Пропавшее место — отказ, и запомненное им не портится.
#[test]
fn a_lost_place_is_a_refusal() {
    let (mut project, vertical) = project_with_a_format();
    let nothing = Knowledge::default();
    let mut readings = Readings::default();
    readings.read(&project, vertical, &nothing).unwrap();
    let format = vertical.format.unwrap();
    project.edit_formats(FrameEdit::Remove(format)).unwrap();
    let lost = readings.read(&project, vertical, &nothing);
    assert_eq!(lost.err(), Some(PlaceGone::Format(format)));
}
