//! Движения клипа глазами движка: вид картинки в каждый миг.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    creative::EffectKind,
    effects::BuiltInEffect,
    mask::MaskVector,
    motion::{Edge, MotionKind, MovePreset, Subject, TravelPreset},
    project::{MediaPlace, MotionEdit},
};
use crate::test_support::DirectEdits;
use media_engine::timeline::VisualStyle;

fn moving(edge: Edge, preset: MovePreset) -> MotionEdit {
    MotionEdit::Add(MotionKind::Move {
        edge,
        movement: preset.movement(Subject::Picture),
    })
}

/// Видео с первой секунды по пятую.
fn filmed() -> (Montage, ClipId) {
    let mut montage = montage();
    let clip = montage.add(MediaKind::Video, range(1.0, 5.0), 10.0);
    (montage, clip)
}

fn look(montage: &Montage, at: f64) -> VisualStyle {
    let timeline = montage.build();
    let style = &timeline.visual_tracks[0].clips[0].style;
    style.visual_at(to_media_time(seconds(at)).into())
}

#[test]
fn a_pop_grows_from_nothing_and_stops_exactly_where_the_knobs_are() {
    let (mut montage, clip) = filmed();
    let still = look(&montage, 3.0);
    montage
        .project
        .edit_clip_motion(clip, moving(Edge::In, MovePreset::Pop))
        .unwrap();
    let start = look(&montage, 1.0);
    assert_eq!((start.scale_x, start.opacity), (0.0, 0.0));
    let grown = look(&montage, 1.15);
    assert!(grown.scale_x > 0.2 && grown.scale_x != still.scale_x);
    for at in [1.6, 3.0, 4.99] {
        assert_eq!(look(&montage, at), still, "на {at} с клип стоит на месте");
    }
}

/// Движение отклоняет клип от ручек и ключей, а не заменяет их.
#[test]
fn a_slide_adds_to_the_place_of_the_clip() {
    let (mut montage, clip) = filmed();
    let project = &mut montage.project;
    let mut style = project.clip(clip).unwrap().style().clone();
    (style.pos_x, style.pos_y) = (300.0, 40.0);
    project
        .set_clip_style(clip, style, &Knowledge::default())
        .unwrap();
    project
        .edit_clip_motion(clip, moving(Edge::Out, MovePreset::Slide))
        .unwrap();
    let place = |at| {
        let look = look(&montage, at);
        (look.offset_x.round(), look.offset_y.round())
    };
    assert_eq!(place(4.0), (300.0, 40.0));
    let width = f64::from(montage.project.settings().frame_size().width());
    assert_eq!(place(5.0), (300.0 - width, 40.0));
}

#[test]
fn a_clip_grows_around_its_pivot() {
    let (mut montage, clip) = filmed();
    let project = &mut montage.project;
    project
        .set_clip_pivot(clip, MaskVector::new(0.0, 540.0), Time::ZERO)
        .unwrap();
    let grow = MotionKind::Travel(TravelPreset::Grow.travel(Subject::Picture));
    project
        .edit_clip_motion(clip, MotionEdit::Add(grow))
        .unwrap();
    // За две секунды клип вырос на 4 %: нижняя середина кадра осталась на месте.
    let look = look(&montage, 3.0);
    assert!((look.scale_y - 1.04).abs() < 1e-5);
    assert!((look.offset_y + 540.0 * 0.04).abs() < 1e-3, "{look:?}");
}

/// У слоя эффектов своей картинки нет: появляясь, он набирает силу.
#[test]
fn a_layer_gains_strength() {
    let (mut montage, _) = filmed();
    let effect = EffectKind::from(BuiltInEffect::Tint);
    let at = range(1.0, 5.0);
    let project = &mut montage.project;
    let place: MediaPlace = project.layer_place(MediaKind::Video, at, None).unwrap();
    let layer = project.insert_effect_layer(effect, at, place).unwrap();
    let edit = MotionEdit::Stretch {
        edge: Edge::In,
        length: seconds(1.0),
    };
    project.edit_clip_motion(layer.main.clip, edit).unwrap();
    let timeline = montage.build();
    let layer = timeline.visual_tracks.last().unwrap().clips.last().unwrap();
    let strength = |at: f64| {
        layer
            .style
            .visual_at(to_media_time(seconds(at)).into())
            .opacity
    };
    assert_eq!(
        [strength(1.0), strength(1.5), strength(3.0)],
        [0.0, 0.5, 1.0]
    );
}
