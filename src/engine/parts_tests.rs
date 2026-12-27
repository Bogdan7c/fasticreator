use super::*;
use crate::test_support::DirectEdits;
use crate::{
    engine::plan::PlaybackPlan,
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        motion::{Edge, MotionKind, MovePreset, Subject},
        project::{ClipContent, ClipSpec, LinkPolicy, MotionEdit, Project, TrackKind},
        repaint::Shade,
        shape::{Shape, ShapeKind},
        time::{Time, TimeRange},
    },
};
use media_engine::time::MediaTime;
use property::KnobValue;

const ORANGE: Shade = Shade([0xff, 0x7a, 0x3d]);

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Графика из двух фигур: снизу `low`, сверху `high`.
fn graphic() -> (Project, ClipId, [ClipId; 2]) {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, secs(4.0)).unwrap();
    let mut shape = |name: &str| {
        let track = project.add_track(TrackKind::Text, name);
        let spec = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
        project.add_clip(track, spec).unwrap()
    };
    let shapes = [shape("T1"), shape("T2")];
    let clip = project
        .fold_into_compound(&shapes, LinkPolicy::PreserveLinks)
        .unwrap()
        .clips[0];
    (project, clip, shapes)
}

fn parts(project: &Project) -> Option<Arc<dyn PartsSource>> {
    let plan = PlaybackPlan::snapshot(project).unwrap();
    let tracks = plan.montage().visual().tracks();
    let clip = tracks
        .iter()
        .flat_map(|track| track.clips())
        .next()
        .unwrap();
    let ClipContent::Compound(inner) = clip.content() else {
        panic!("это графика");
    };
    parts_of(clip, plan.compound(*inner))
}

/// Нетронутая графика ничего лишнего не считает.
#[test]
fn an_untouched_graphic_has_nothing_to_change() {
    let (project, ..) = graphic();
    assert!(parts(&project).is_none());
}

/// Новый цвет с ключами доходит до движка таким, каким стоит на курсоре.
#[test]
fn a_keyed_color_reaches_the_engine() {
    let (mut project, clip, _) = graphic();
    let paint = KeyframeParameter::Paint(ORANGE.id().unwrap());
    for (at, red) in [(0.0, 0.0), (2.0, 1.0)] {
        let color = KnobValue::Color([red, 0.0, 0.0, 1.0]);
        project
            .set_clip_keyframe(clip, paint, secs(at), color)
            .unwrap();
    }
    let look = parts(&project)
        .unwrap()
        .parts_at(MediaTime::from_secs_f64(1.0).into());
    let [repaint] = look.repaints[..] else {
        panic!("{look:?}");
    };
    assert_eq!(repaint.from, ORANGE.0);
    assert!(repaint.to[0] > 0.1 && repaint.to[0] < 0.9, "{repaint:?}");
}

/// Draw рисует детали одну за другой, начиная с нижней.
#[test]
fn parts_are_drawn_from_below() {
    let (mut project, clip, _) = graphic();
    let movement = MovePreset::Draw.movement(Subject::Graphic);
    let edge = Edge::In;
    let motion = MotionEdit::Add(MotionKind::Move { edge, movement });
    project.edit_clip_motion(clip, motion).unwrap();
    let source = parts(&project).unwrap();
    let inside = PlaybackPlan::snapshot(&project).unwrap();
    let id = project.clip(clip).unwrap().compound().unwrap();
    let inside = inside.compound(id).unwrap().visual().tracks().to_vec();
    let [high, low] = [0, 1].map(|track: usize| inside[track].clips()[0].id().value());
    let look = source.parts_at(MediaTime::from_secs_f64(0.5).into());
    assert!(
        look.sketches[&low].line > look.sketches[&high].line,
        "{look:?}"
    );
    let look = source.parts_at(MediaTime::from_secs_f64(3.0).into());
    assert!(look.sketches.values().all(|one| *one == Sketch::WHOLE));
}
