use super::*;
use crate::model::knowledge::Knowledge;
use crate::test_support::DirectEdits;
use crate::{
    engine::plan::PlaybackPlan,
    model::{
        clip_style::ClipStyle,
        keyframe::{KeyframeParameter, StyleParameter},
        mask::MaskVector,
        motion::{Edge, MotionKind, MovePreset, Subject},
        project::{ClipSpec, MotionEdit, Project, TrackKind},
        shape::{ShapeEdit, ShapeKind, ShapeKnob},
        time::{Time, TimeRange},
    },
};
use media_engine::{
    time::MediaTime,
    timeline::{LineSide, LineTip},
};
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
    project
        .set_clip_style(clip, large, &Knowledge::default())
        .unwrap();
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
    let mut bottom = ClipStyle::default();
    bottom.pivot = MaskVector::new(0.0, 135.0);
    project
        .set_clip_style(clip, bottom, &Knowledge::default())
        .unwrap();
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

fn at(seconds: f64) -> MediaTime {
    crate::engine::timeline::to_media_time(secs(seconds))
}

/// Движение Draw доводит линию до целой, а на выходе стирает её. Концы и пунктир до движка доходят.
#[test]
fn an_arrow_draws_itself_at_the_start_of_the_clip() {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, secs(4.0)).unwrap();
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Arrow), range);
    let clip = project.add_clip(track, spec).unwrap();
    assert!(matches!(content_of(&project), ShapeContent::Constant(_)));
    let dashed = [on(ShapeKnob::Dashed, KnobValue::Flag(true))];
    project
        .edit_clip_shape(clip, ShapeEdit::Values(dashed.into()))
        .unwrap();
    for edge in Edge::BOTH {
        let movement = MovePreset::Draw.movement(Subject::Drawing);
        let kind = MotionKind::Move { edge, movement };
        project
            .edit_clip_motion(clip, MotionEdit::Add(kind))
            .unwrap();
    }
    let content = content_of(&project);
    assert!(matches!(content, ShapeContent::Animated(_)));
    let drawn = |seconds| {
        let (line, _) = content.at(at(seconds)).into_owned().line.unwrap();
        assert_eq!(line.tips, [LineTip::None, LineTip::Arrow]);
        assert!(line.dashes.is_some());
        line.drawn
    };
    assert_eq!(drawn(0.0), [0.0, 0.0]);
    let half = drawn(0.4)[1];
    assert!((half - 0.5).abs() < 0.05, "{half}");
    assert_eq!(drawn(2.0), [0.0, 1.0]);
    assert!(drawn(3.8)[1] < 0.3);
}

/// Титру и видео рисовать нечего: чужое движение документ не берёт.
#[test]
fn only_shapes_draw_themselves() {
    for subject in [Subject::Letters, Subject::Picture, Subject::Layer] {
        let movement = MovePreset::Draw.movement(Subject::Drawing);
        let edge = Edge::In;
        assert!(
            !MotionKind::Move { edge, movement }.suits(subject),
            "{subject:?}"
        );
        assert!(!MovePreset::for_subject(subject).any(|one| one == MovePreset::Draw));
    }
}

/// Клип разрезали посреди превращения: картинка по обе стороны разреза та же, что была.
#[test]
fn a_cut_does_not_change_a_transformation() {
    let (mut project, clip) = outlined();
    let form = KeyframeParameter::Shape(ShapeKnob::Form.id());
    let kind = |name: &str| KnobValue::Form(property::Form::Named(Id::new(name).unwrap()));
    for (at, name) in [(0.0, "ellipse"), (4.0, "star")] {
        project
            .set_clip_keyframe(clip, form, secs(at), kind(name))
            .unwrap();
    }
    let look = |project: &Project, clip: usize, at: f64| {
        let plan = PlaybackPlan::snapshot(project).unwrap();
        let clip = &plan.montage().visual().tracks()[0].clips()[clip];
        let content = shape_content(clip.shape().unwrap(), clip);
        let at = media_engine::time::MediaTime::from_ticks(secs(at).ticks());
        content.at(at).into_owned()
    };
    let whole = [1.0, 3.0].map(|at| look(&project, 0, at));
    assert!(matches!(
        whole[0].figure,
        media_engine::timeline::ShapeFigure::Between(_)
    ));
    project.split_clip(clip, secs(1.6)).unwrap();
    let shares = |look: &ShapeLook| format!("{:.3?}", look.figure);
    assert_eq!(shares(&look(&project, 0, 1.0)), shares(&whole[0]));
    assert_eq!(shares(&look(&project, 1, 3.0)), shares(&whole[1]));
}
