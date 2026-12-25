use super::*;
use crate::{
    engine::plan::PlaybackPlan,
    model::{
        clip_style::ClipStyle,
        keyframe::{KeyframeParameter, StyleParameter},
        mask::MaskVector,
        project::{ClipSpec, Project, TrackKind},
        shape::{ShapeEdit, ShapeKind, ShapeKnob},
        time::{Time, TimeRange},
    },
};
use media_engine::timeline::LineSide;
use property::{Id, KnobValue};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn on(knob: ShapeKnob, value: impl Into<KnobValue>) -> (Id, KnobValue) {
    (knob.id(), value.into())
}

fn content_of(project: &Project) -> ShapeContent {
    let plan = PlaybackPlan::snapshot(project).unwrap();
    let track = &plan.montage().visual().tracks()[0];
    let clip = &track.clips()[0];
    shape_content(clip.shape().unwrap(), clip)
}

fn outlined() -> (Project, crate::model::ids::ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, secs(4.0)).unwrap();
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
    let clip = project.add_clip(track, spec).unwrap();
    let values = [
        on(ShapeKnob::Outline, KnobValue::Flag(true)),
        on(ShapeKnob::OutlineWidth, 10.0),
    ];
    let edit = ShapeEdit::Values(values.into());
    project.edit_clip_shape(clip, edit).unwrap();
    (project, clip)
}

/// Клип увеличили вдвое — линия на экране прежняя. Просят расти — растёт.
#[test]
fn a_line_answers_to_the_scale_of_its_clip() {
    let (mut project, clip) = outlined();
    let mut large = ClipStyle::default();
    large.set_scale_axes(200.0, 200.0);
    project.set_clip_style(clip, large).unwrap();
    let ShapeContent::Constant(look) = content_of(&project) else {
        panic!("ничего не движется");
    };
    let (line, _) = look.line.unwrap();
    assert_eq!((line.width, line.stretch), (10.0, [2.0, 2.0]));
    assert_eq!(line.side, LineSide::Inside);

    let grows = ShapeEdit::Values([on(ShapeKnob::OutlineScales, KnobValue::Flag(true))].into());
    project.edit_clip_shape(clip, grows).unwrap();
    let look = content_of(&project).at(MediaTime::ZERO).into_owned();
    assert_eq!(look.line.unwrap().0.stretch, [1.0, 1.0]);
}

/// Масштаб с ключами меняет и толщину линии навстречу, хотя сами ручки фигуры стоят.
#[test]
fn a_moving_scale_makes_the_picture_move_too() {
    let (mut project, clip) = outlined();
    let scale = KeyframeParameter::Style(StyleParameter::Scale);
    project
        .set_clip_keyframe(clip, scale, Time::ZERO, 100.0)
        .unwrap();
    project
        .set_clip_keyframe(clip, scale, secs(2.0), 300.0)
        .unwrap();
    let content = content_of(&project);
    assert!(matches!(content, ShapeContent::Animated(_)));
    let stretch = |at: f64| {
        let look = content.at(MediaTime::from_secs_f64(at)).into_owned();
        look.line.unwrap().0.stretch
    };
    assert_eq!(stretch(0.0), [1.0, 1.0]);
    assert_eq!(stretch(3.0), [3.0, 3.0]);
}

#[test]
fn a_keyed_height_reaches_the_engine_growing_from_the_pivot() {
    let (mut project, clip) = outlined();
    let bottom = ClipStyle {
        pivot: MaskVector::new(0.0, 135.0),
        ..ClipStyle::default()
    };
    project.set_clip_style(clip, bottom).unwrap();
    let height = KeyframeParameter::Shape(ShapeKnob::Height.id());
    project
        .set_clip_keyframe(clip, height, Time::ZERO, 270.0)
        .unwrap();
    project
        .set_clip_keyframe(clip, height, secs(1.0), 470.0)
        .unwrap();
    let look = content_of(&project)
        .at(MediaTime::from_secs_f64(2.0))
        .into_owned();
    assert_eq!(look.size, [480.0, 470.0]);
    assert_eq!(look.shift[0], 0.0);
    assert!((look.shift[1] + 100.0).abs() < 1e-3, "{:?}", look.shift);
}
