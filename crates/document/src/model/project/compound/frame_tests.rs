use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    ids::ClipId,
    project::{ClipSpec, LaidArea, LinkPolicy, TrackKind},
    ruler,
    shape::{Shape, ShapeKind},
    text::TextEdit,
    time::{Time, TimeRange},
};

const OWN: (u32, u32) = (1920, 1080);

/// Звезда и длинный титр с переносом, сложенные в графику с кадром 1920×1080.
fn stage(outer: (u32, u32)) -> (Project, CompoundId, ClipId) {
    let mut project = Project::new(ProjectSettings::default());
    let own = FrameSize::new(OWN.0, OWN.1).unwrap();
    project.set_settings(project.project_settings().with_frame_size(own));
    let span = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap();
    let mut put = |spec| {
        let track = project.add_track(TrackKind::Text, "");
        project.add_clip(track, spec).unwrap()
    };
    let star = put(ClipSpec::shape(Shape::new(ShapeKind::Star), span));
    let words = "The Free City of Bila Tserkva and all its suburbs";
    let title = put(ClipSpec::text("Title", words, span));
    let hold = TextEdit::Hold(Some(crate::model::pivot::PivotSpot::LEFT));
    project
        .edit_clip_text(title, hold, &Knowledge::default())
        .unwrap();
    for (clip, x, y) in [(star, -600.0, 300.0), (title, -500.0, 300.0)] {
        let mut style = project.clip(clip).unwrap().style().clone();
        (style.pos_x, style.pos_y) = (x, y);
        project
            .set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
    }
    let folded = project
        .fold_into_compound(
            &[star, title],
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    project.set_frame_inside(folded.compound, own);
    let outer = FrameSize::new(outer.0, outer.1).unwrap();
    project.set_settings(project.project_settings().with_frame_size(outer));
    project.tie_together(&Knowledge::default());
    (project, folded.compound, folded.clips[0])
}

fn area(project: &Project, clips: &[ClipId]) -> LaidArea {
    ruler::area_on_frame(
        project,
        clips,
        Time::try_from_secs_f64(1.0).unwrap(),
        &Knowledge::default(),
    )
    .unwrap()
}

#[track_caller]
fn assert_same(left: LaidArea, right: LaidArea) {
    let is_near = |left: MaskVector, right: MaskVector| {
        (left.x - right.x).abs() < 1.5 && (left.y - right.y).abs() < 1.5
    };
    assert!(
        is_near(left.center, right.center) && is_near(left.size, right.size),
        "{left:?} и {right:?}"
    );
}

/// Графика вписана в чужой кадр целиком: в 4K всё вдвое больше, в вертикальном уже, и ничего не обрезано.
#[test]
fn a_graphic_with_its_own_frame_fits_any_project() {
    let (project, _, clip) = stage(OWN);
    let usual = area(&project, &[clip]);
    for (outer, growth) in [
        ((3840, 2160), 2.0),
        ((1080, 1920), 0.5625),
        ((1280, 720), 2.0 / 3.0),
    ] {
        let (project, compound, clip) = stage(outer);
        assert!((project.growth_of(compound) - growth).abs() < 1e-4);
        let expected = LaidArea {
            center: usual.center.times(growth),
            size: usual.size.times(growth),
        };
        assert_same(area(&project, &[clip]), expected);
    }
}

/// Внутри графики кадр её, а в проект он не уходит.
#[test]
fn an_opened_graphic_shows_its_own_frame() {
    let (mut project, compound, _) = stage((1080, 1920));
    let settings = project.project_settings();
    project
        .enter_sequence(SequenceId::Compound(compound))
        .unwrap();
    let own = FrameSize::new(OWN.0, OWN.1).unwrap();
    assert_eq!(project.settings().frame_size(), own);
    assert_eq!(project.project_settings(), settings);
    project.enter_sequence(SequenceId::Root).unwrap();
    assert_eq!(project.settings(), settings);
}

/// Детали, вынутые в монтаж, остаются там, где их видели.
#[test]
fn breaking_apart_keeps_the_picture() {
    for outer in [(3840, 2160), (1080, 1920)] {
        let (mut project, _, clip) = stage(outer);
        let before = area(&project, &[clip]);
        let parts = project
            .unfold_compounds(&[clip], LinkPolicy::PreserveLinks, &Knowledge::default())
            .unwrap();
        project.tie_together(&Knowledge::default());
        assert_same(area(&project, &parts.clips), before);
    }
}

#[test]
fn the_frame_survives_the_file() {
    let (project, compound, _) = stage((3840, 2160));
    let bytes = crate::project_file::encode(&project).unwrap();
    let read = crate::project_file::decode(&bytes).unwrap();
    assert_eq!(
        read.compound(compound).unwrap().frame(),
        project.compound(compound).unwrap().frame()
    );
    assert!(read == project);
}
