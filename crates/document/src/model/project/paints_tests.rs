use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    keyframe::KeyframeParameter,
    project::{ClipSpec, LinkPolicy, TrackKind},
    shape::{Shape, ShapeEdit, ShapeKind, ShapeKnob},
    text::TextStyle,
    time::{Time, TimeRange},
};
use property::{Id, KnobValue};

const RED: Shade = Shade([255, 0, 0]);
const BLUE: Shade = Shade([0, 0, 255]);

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn span() -> TimeRange {
    TimeRange::new(Time::ZERO, secs(4.0)).unwrap()
}

/// Графика: две красные фигуры, одна из них полупрозрачная, синяя и белый титр.
fn graphic() -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let mut clips = Vec::new();
    for [red, green, blue, alpha] in [
        [0.0, 0.0, 1.0, 1.0],
        [1.0, 0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0, 0.3],
    ] {
        let mut shape = Shape::new(ShapeKind::Star);
        let color = KnobValue::Color([red, green, blue, alpha]);
        shape.edit(ShapeEdit::Values(
            [(ShapeKnob::FillColor.id(), color)].into(),
        ));
        let track = project.add_track(TrackKind::Text, "");
        clips.push(
            project
                .add_clip(track, ClipSpec::shape(shape, span()))
                .unwrap(),
        );
    }
    let track = project.add_track(TrackKind::Text, "");
    let title = ClipSpec::text("Title", "Name", span());
    clips.push(project.add_clip(track, title).unwrap());
    let folded = project
        .fold_into_compound(&clips, LinkPolicy::PreserveLinks, &Knowledge::default())
        .unwrap();
    (project, folded.clips[0])
}

fn id(shade: Shade) -> Id {
    shade.id().unwrap()
}

fn color(parts: [f32; 4]) -> KnobValue {
    KnobValue::Color(parts)
}

/// Одинаковые цвета собраны в один, непрозрачность их не делит, а самый частый стоит первым.
#[test]
fn equal_colors_are_one_swatch() {
    let (project, clip) = graphic();
    let compound = project.clip(clip).unwrap().compound().unwrap();
    let palette = project.palette(compound, None);
    assert_eq!((palette[0].shade, palette[0].parts), (RED, 2));
    let mut rest: Vec<_> = palette[1..].iter().map(|one| one.shade).collect();
    rest.sort_unstable();
    let mut wanted = vec![BLUE, Shade::from(TextStyle::default().look.color)];
    wanted.sort_unstable();
    assert_eq!(rest, wanted);
}

/// Перекраска живёт на клипе: у копии цвета прежние, а сброс возвращает их и здесь.
#[test]
fn a_repaint_belongs_to_its_clip() {
    let (mut project, clip) = graphic();
    let compound = project.clip(clip).unwrap().compound().unwrap();
    let before = project.palette(compound, None);
    let green = KnobValues::from([(id(RED), color([0.0, 1.0, 0.0, 1.0]))]);
    assert_eq!(project.repaint_clip(clip, &green), Ok(EditOutcome::Changed));
    assert_eq!(
        project.repaint_clip(clip, &green),
        Ok(EditOutcome::Unchanged)
    );
    let changes = |project: &Project| {
        let clip = project.clip(clip).unwrap();
        clip.repaint().unwrap().changes_at(Time::ZERO)
    };
    assert_eq!(changes(&project), [(RED, [0.0, 1.0, 0.0, 1.0])]);
    assert_eq!(
        project.palette(compound, None),
        before,
        "внутри всё по-прежнему"
    );
    project.reset_paint(clip).unwrap();
    assert!(changes(&project).is_empty());
}

/// Разрезанная графика не меняет цвета на шве: у каждой половины свой кусок ключей.
#[test]
fn a_cut_keeps_the_keyed_color() {
    let (mut project, clip) = graphic();
    let paint = KeyframeParameter::Paint(id(RED));
    for (at, green) in [(0.0, 0.0), (4.0, 1.0)] {
        project
            .set_clip_keyframe(clip, paint, secs(at), color([0.0, green, 0.0, 1.0]))
            .unwrap();
    }
    let at = secs(3.0);
    let whole = project.clip(clip).unwrap().parameter_at(paint, at).unwrap();
    project
        .split_clips(&[clip], secs(2.0), LinkPolicy::PreserveLinks)
        .unwrap();
    let right = project
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .find(|one| one.start() == secs(2.0))
        .unwrap();
    let KnobValue::Color(shown) = right.parameter_at(paint, at).unwrap() else {
        panic!("это цвет");
    };
    let KnobValue::Color(wanted) = whole else {
        panic!("это цвет");
    };
    assert!((shown[1] - wanted[1]).abs() < 0.02, "{shown:?} {wanted:?}");
}

/// Красить можно только составной клип.
#[test]
fn a_shape_has_no_repaint() {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "");
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Star), span());
    let clip = project.add_clip(track, spec).unwrap();
    let green = KnobValues::from([(id(RED), color([0.0, 1.0, 0.0, 1.0]))]);
    let refused = project.repaint_clip(clip, &green);
    assert_eq!(refused, Err(ClipOpError::CompoundNotFound));
    assert!(project.clip(clip).unwrap().repaint().is_none());
}
