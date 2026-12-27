#![allow(clippy::unwrap_used)]
//! Плитка библиотеки показывает рисунок крупно, а сам проект от этого прежний.
use super::*;
use crate::model::{
    drawing::{Drawing, DrawingFile, DrawnPart},
    ids::ClipId,
    mask::MaskVector,
    project::Clip,
    settings::ProjectSettings,
    shape::{Shape, ShapeKind},
};

const SHARE: f32 = 0.8;

fn tile() -> FrameSize {
    FrameSize::new(1920, 1128).unwrap()
}

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn clips_of(project: &Project) -> impl Iterator<Item = &Clip> {
    project.tracks().iter().flat_map(Track::clips)
}

/// Две мелкие фигуры в углу большого листа.
fn small_drawing() -> Drawing {
    let part = |name: &str, x: f32| DrawnPart {
        name: name.to_owned(),
        shape: Shape::new(ShapeKind::Rectangle),
        place: MaskVector::new(x, -400.0),
    };
    let parts = vec![part("Left", 600.0), part("Right", 700.0)];
    Drawing {
        name: "logo.svg".into(),
        file: DrawingFile {
            path: "/art/logo.svg".into(),
            print: 1,
            is_followed: true,
            scale_millionths: 1_000_000,
            names: parts.iter().map(|part| part.name.clone()).collect(),
        },
        parts,
    }
}

#[test]
fn a_drawing_fills_its_tile_and_the_project_stays() {
    let nothing = Knowledge::default();
    let mut project = Project::new(ProjectSettings::default());
    let drawing = project.add_drawing(small_drawing(), seconds(3.0)).unwrap();
    let before = project.clone();
    let stage = project
        .drawing_close_up(drawing, (tile(), SHARE), &nothing)
        .unwrap();
    assert_eq!(stage.settings().frame_size(), tile());
    let parts: Vec<ClipId> = clips_of(&stage).map(Clip::id).collect();
    let area = ruler::area_on_frame(&stage, &parts, Time::ZERO, &nothing).unwrap();
    assert!(
        area.center.length() < 1.0,
        "рисунок не посередине: {area:?}"
    );
    let shares = [
        area.size.x / tile().width() as f32,
        area.size.y / tile().height() as f32,
    ];
    let largest = shares[0].max(shares[1]);
    assert!((largest - SHARE).abs() < 0.01, "{area:?}");
    // Детали выросли вместе, а не каждая сама по себе.
    let places: Vec<_> = clips_of(&stage).map(|clip| clip.style().pos_x).collect();
    assert_eq!(places.len(), 2);
    assert!((places[0] + places[1]).abs() < 1.0, "{places:?}");
    assert_eq!(project, before);
    let lost = CompoundId::from_value(u64::MAX);
    assert!(
        project
            .drawing_close_up(lost, (tile(), SHARE), &nothing)
            .is_none()
    );
}

/// Подложка ложится под всё остальное и ничего не двигает.
#[test]
fn a_backdrop_lies_beneath() {
    let nothing = Knowledge::default();
    let mut project = Project::new(ProjectSettings::default());
    let drawing = project.add_drawing(small_drawing(), seconds(3.0)).unwrap();
    let stage = project
        .drawing_close_up(drawing, (tile(), SHARE), &nothing)
        .unwrap();
    let above = clips_of(&stage).map(Clip::id).collect::<Vec<_>>();
    let span = crate::model::time::TimeRange::new(Time::ZERO, seconds(3.0)).unwrap();
    let backdrop = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), span);
    let laid = stage.laid_on(backdrop).unwrap();
    let rows: Vec<_> = clips_of(&laid).map(Clip::id).collect();
    assert_eq!(rows.len(), above.len() + 1);
    assert_eq!(rows[..above.len()], above[..]);
}
