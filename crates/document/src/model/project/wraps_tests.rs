use super::*;
use crate::model::{
    project::{ClipSpec, TrackKind},
    shape::ShapeKind,
    time::TimeRange,
};

const FRAME: LaidArea = LaidArea {
    center: MaskVector::ZERO,
    size: MaskVector::new(400.0, 100.0),
};

fn scene(kind: ShapeKind) -> (Project, ClipId, ClipId) {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(1_000_000)).unwrap();
    let above = project.add_track(TrackKind::Text, "T2");
    let below = project.add_track(TrackKind::Text, "T1");
    let title = project.add_clip(above, ClipSpec::text("Name", "Anna", range));
    let plate = project.add_clip(below, ClipSpec::shape(Shape::new(kind), range));
    (project, plate.unwrap(), title.unwrap())
}

fn frames(after: LaidArea) -> FittedFrames {
    FittedFrames {
        before: FRAME,
        after,
    }
}

/// Точка вращения идёт за серединой плашки, а сама плашка от этого не едет.
#[test]
fn the_pivot_stays_in_the_middle_of_the_plate() {
    let (mut project, plate, title) = scene(ShapeKind::Rectangle);
    let before = project.clip(plate).unwrap().style().middle();
    let after = LaidArea {
        center: MaskVector::new(120.0, 30.0),
        ..FRAME
    };
    project
        .wrap_titles(
            plate,
            &[title],
            frames(after),
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap();
    let style = project.clip(plate).unwrap().style();
    assert_eq!(style.pivot, after.center);
    assert_eq!(style.middle(), before);
    assert!(project.clip(title).unwrap().belonging().is_some());
}

/// Титр, у которого уже есть хозяин, плашка облегает, но себе не забирает.
#[test]
fn a_title_with_a_parent_keeps_it() {
    let (mut project, plate, title) = scene(ShapeKind::Rectangle);
    let group = project
        .group_clips(
            &[title],
            MaskVector::ZERO,
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap();
    let wrapped = project.wrap_titles(
        plate,
        &[title],
        frames(FRAME),
        Time::ZERO,
        &Knowledge::default(),
    );
    assert_eq!(wrapped, Ok(EditOutcome::Changed));
    let own = project.clip(title).unwrap().belonging().unwrap();
    assert_eq!(own.pieces, [group]);
    let again = project.wrap_titles(
        plate,
        &[title],
        frames(FRAME),
        Time::ZERO,
        &Knowledge::default(),
    );
    assert_eq!(again, Ok(EditOutcome::Unchanged));
}

/// Звезда текста не облегает, а отказ ничего не меняет.
#[test]
fn a_star_does_not_wrap_text() {
    let (mut project, star, title) = scene(ShapeKind::Star);
    let before = project.clone();
    let refused = project.wrap_titles(
        star,
        &[title],
        frames(FRAME),
        Time::ZERO,
        &Knowledge::default(),
    );
    assert_eq!(refused, Err(ClipOpError::ParentRejected));
    let itself = project.wrap_titles(
        star,
        &[star],
        frames(FRAME),
        Time::ZERO,
        &Knowledge::default(),
    );
    assert_eq!(itself, Err(ClipOpError::ParentRejected));
    assert_eq!(project, before);
}

/// Левый край плашки оттянули: то, что ей принадлежит, осталось на месте.
#[test]
fn children_stay_when_the_side_of_their_parent_is_pulled() {
    let (mut project, plate, title) = scene(ShapeKind::Rectangle);
    project
        .set_clip_parent(title, Some(plate), Time::ZERO, &Knowledge::default())
        .unwrap();
    let mut style = project.clip(plate).unwrap().style().clone();
    style.rotation = 40.0;
    style.set_scale_axes(130.0, 130.0);
    project
        .set_clip_style(plate, style, &Knowledge::default())
        .unwrap();
    let shown = |project: &Project| {
        let sights = project.sights_of(title, &Knowledge::default());
        let title = project.clip(title).unwrap();
        title.shown_style_at(Time::ZERO, &sights).middle()
    };
    let before = shown(&project);
    let pulled = LaidArea {
        center: MaskVector::new(-80.0, 0.0),
        size: MaskVector::new(640.0, 270.0),
    };
    project.frame_clip_shape(plate, pulled, Time::ZERO).unwrap();
    assert!(shown(&project).minus(before).length() < 0.05);
}

/// Плашку нарисовали после титра, и она легла на него. Облегая титр, она встаёт под ним, а не прячет его.
#[test]
fn a_plate_drawn_over_its_title_goes_beneath_it() {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(1_000_000)).unwrap();
    let rows = ["T3", "T2", "T1"].map(|name| project.add_track(TrackKind::Text, name));
    let plate = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
    let plate = project.add_clip(rows[0], plate).unwrap();
    let mut title = |row, name: &str| {
        let title = ClipSpec::text(name, name, range);
        project.add_clip(row, title).unwrap()
    };
    let (title, stranger) = (title(rows[1], "Anna"), title(rows[2], "Other"));
    project
        .wrap_titles(
            plate,
            &[title],
            frames(FRAME),
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap();
    let order = |project: &Project| -> Vec<ClipId> {
        let clips = project.tracks().iter().flat_map(|track| track.clips());
        clips.map(Clip::id).collect()
    };
    assert_eq!(order(&project), [title, plate, stranger]);
    // Подняли рукой и добавили второй титр: порядок остаётся за человеком.
    let start = project.clip(plate).unwrap().start();
    project.move_clip(plate, rows[0], start).unwrap();
    let both = [title, stranger];
    project
        .wrap_titles(
            plate,
            &both,
            frames(FRAME),
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap();
    assert_eq!(order(&project), [plate, title, stranger]);
}
