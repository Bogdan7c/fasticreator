use crate::model::{
    clip_style::ClipStyle,
    keyframe::{KeyframeParameter, StyleParameter},
    mask::MaskVector,
    project::{Clip, ClipOpError, ClipSpec, EditOutcome, Project, TrackKind},
    shape::{Shape, ShapeEdit, ShapeKind, ShapeKnob},
    time::{Time, TimeRange},
};
use property::KnobValue;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn drawn() -> (Project, crate::model::ids::ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, secs(4.0)).unwrap();
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
    let clip = project.add_clip(track, spec).unwrap();
    (project, clip)
}

fn height(value: f32) -> ShapeEdit {
    ShapeEdit::Values([(ShapeKnob::Height.id(), value.into())].into())
}

/// Край фигуры на экране: доля её высоты от середины, −1 — верх, 1 — низ.
fn edge(clip: &Clip, at: f64, side: f32) -> f32 {
    let at = secs(at);
    let area = clip.shape_area(at).unwrap();
    let place = MaskVector::new(area.center.x, area.center.y + side * area.size.y / 2.0);
    clip.evaluated_style_at(at).on_frame(place).y
}

#[test]
fn a_shape_lives_on_a_title_track_and_has_no_sound_or_file() {
    let (mut project, id) = drawn();
    let clip = project.clip(id).unwrap();
    assert_eq!(clip.media_source(), None);
    assert!(!clip.has_material());
    assert_eq!(clip.title(), "Rectangle");
    let video = project.add_track(TrackKind::Video, "V1");
    let range = TimeRange::new(Time::ZERO, secs(1.0)).unwrap();
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Star), range);
    assert!(project.add_clip(video, spec).is_err(), "не на видеодорожке");
}

/// Новая высота прибавляется с той стороны, где нет точки вращения, и точка остаётся на своём краю.
#[test]
fn a_new_size_grows_away_from_the_pivot() {
    let (mut project, id) = drawn();
    let bottom = MaskVector::new(0.0, 135.0);
    let style = ClipStyle {
        pivot: bottom,
        pos_y: 40.0,
        ..ClipStyle::default()
    };
    project.set_clip_style(id, style).unwrap();
    let before = edge(project.clip(id).unwrap(), 0.0, 1.0);
    assert_eq!(
        project.edit_clip_shape(id, height(500.0)),
        Ok(EditOutcome::Changed)
    );
    let clip = project.clip(id).unwrap();
    assert_eq!(edge(clip, 0.0, 1.0), before, "низ стоит");
    assert_eq!(edge(clip, 0.0, -1.0), before - 500.0);
    assert_eq!(clip.style().pivot, MaskVector::new(0.0, 250.0));
    assert_eq!(
        project.edit_clip_shape(id, height(500.0)),
        Ok(EditOutcome::Unchanged)
    );
}

/// Высота с ключами: низ стоит всё время. Последний ключ сняли — картинка не прыгнула.
#[test]
fn keys_of_the_size_keep_the_pivot_still_and_leave_without_a_jump() {
    let (mut project, id) = drawn();
    let bottom = ClipStyle {
        pivot: MaskVector::new(0.0, 135.0),
        ..ClipStyle::default()
    };
    project.set_clip_style(id, bottom).unwrap();
    let knob = KeyframeParameter::Shape(ShapeKnob::Height.id());
    project
        .set_clip_keyframe(id, knob, Time::ZERO, 270.0)
        .unwrap();
    project
        .set_clip_keyframe(id, knob, secs(2.0), 540.0)
        .unwrap();
    let clip = project.clip(id).unwrap();
    assert_eq!(clip.animated_parameters(), [knob]);
    for at in [0.0, 0.7, 2.0, 3.0] {
        assert!((edge(clip, at, 1.0) - 135.0).abs() < 1e-3, "{at}");
    }
    assert_eq!(edge(clip, 3.0, -1.0), 135.0 - 540.0);
    assert!(clip.moves_on_screen(), "растущей фигуре нужен смаз");

    project.delete_clip_keyframe(id, knob, Time::ZERO).unwrap();
    project.delete_clip_keyframe(id, knob, secs(2.0)).unwrap();
    let clip = project.clip(id).unwrap();
    assert!(!clip.is_animated());
    assert_eq!(
        (edge(clip, 0.0, -1.0), edge(clip, 0.0, 1.0)),
        (-405.0, 135.0)
    );
}

/// Ключи цвета и размера ездят вместе с клипом: разрез, копия, заморозка.
#[test]
fn keys_travel_with_the_clip() {
    let (mut project, id) = drawn();
    let color = KeyframeParameter::Shape(ShapeKnob::FillColor.id());
    let (red, blue) = ([1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]);
    for (at, value) in [(0.0, red), (4.0, blue)] {
        project
            .set_clip_keyframe(id, color, secs(at), KnobValue::Color(value))
            .unwrap();
    }
    let middle = project.clip(id).unwrap().parameter_at(color, secs(2.0));
    let right = project.split_clip(id, secs(2.0)).unwrap();
    let start = project.clip(right).unwrap().parameter_at(color, secs(2.0));
    assert_eq!(start, middle, "цвет на разрезе не изменился");
    assert_eq!(
        project.clip(id).unwrap().parameter_label(color).as_deref(),
        Some("Fill color")
    );
}

#[test]
fn only_a_shape_takes_shape_edits() {
    let (mut project, id) = drawn();
    let track = project.add_track(TrackKind::Text, "T2");
    let range = TimeRange::new(Time::ZERO, secs(1.0)).unwrap();
    let title = project
        .add_clip(track, ClipSpec::text("a", "a", range))
        .unwrap();
    assert_eq!(
        project.edit_clip_shape(title, height(5.0)),
        Err(ClipOpError::ShapeExpected)
    );
    let knob = KeyframeParameter::Shape(ShapeKnob::Height.id());
    assert!(
        project
            .set_clip_keyframe(title, knob, Time::ZERO, 3.0)
            .is_err()
    );
    // Обрезки у фигуры нет: связать её или записать рукой нельзя.
    let clip = project.clip(id).unwrap();
    assert!(!clip.takes_lead(StyleParameter::CropLeft.into()));
    assert!(clip.takes_lead(knob));
}
