//! Падающие клипы в готовом кадре.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::test_support::DirectEdits;
use crate::{
    engine::solids::{SolidsWorks, Stock},
    model::{
        ids::ClipId,
        physics::{Physics, PhysicsKnob, PhysicsRole},
        shape::{Shape, ShapeKind},
    },
};
use media_engine::{
    render::{FrameRenderer, RenderPace},
    test_support::{Pixels, gpu, read_pixels},
};
use property::{Id, KnobValue};

const FRAME: PixelSize = PixelSize {
    width: 640,
    height: 360,
};

fn shoot(montage: &Montage, at: f64) -> Pixels {
    let solids = SolidsWorks::new(gpu(), Arc::new(|| {})).unwrap();
    let stock = Stock {
        offline: HashSet::new(),
        shelves: shelf(),
        permits: EffectPermits::default(),
        purpose: crate::engine::plan::Purpose::Final,
    };
    let plan = PlaybackPlan::snapshot_with(
        &montage.project,
        &Knowledge::default(),
        Some(solids.maker(stock)),
    )
    .unwrap();
    let timeline = build_timeline(
        &plan,
        &HashSet::new(),
        &SoundAutomation::default(),
        &shelf(),
        &EffectPermits::default(),
    );
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let frame = renderer.render(&timeline, to_media_time(seconds(at)), FRAME);
    let frame = frame.unwrap();
    assert_eq!(frame.issues, []);
    read_pixels(&frame)
}

/// Какая часть строк `rows` светится: от первой светлой до последней.
fn lit_rows(pixels: &Pixels) -> Option<(usize, usize)> {
    let dots = pixels.tight();
    let mut rows = dots.chunks(4 * 640).enumerate();
    let is_lit = |row: &[u8]| row.chunks(4).any(|dot| dot[0] > 60);
    let first = rows.find(|(_, row)| is_lit(row))?.0;
    let last = rows.rfind(|(_, row)| is_lit(row));
    Some((first, last.map_or(first, |(number, _)| number)))
}

fn put(montage: &mut Montage, spec: ClipSpec) -> ClipId {
    let track = montage.project.add_track(TrackKind::Text, "T");
    let physics = Physics::new(PhysicsRole::Solid);
    montage
        .project
        .add_clip(track, spec.with_physics(physics))
        .unwrap()
}

fn choose(montage: &mut Montage, clip: ClipId, knob: PhysicsKnob, name: &str) {
    let value = KnobValue::Choice(Id::new(name).unwrap());
    let values = [(knob.id(), value)];
    let project = &mut montage.project;
    project.set_physics_values(clip, &values.into()).unwrap();
}

/// Титр поднят над серединой и увеличен. Сначала он стоит ровно там же, где без физики, потом буквы лежат внизу
/// кадра, и ни одну не срезал край картинки титра.
#[test]
fn letters_leave_their_own_canvas() {
    for pieces in ["letters", "words", "whole"] {
        let mut montage = montage();
        let title = put(&mut montage, ClipSpec::text("T", "FALL", range(0.0, 5.0)));
        choose(&mut montage, title, PhysicsKnob::Pieces, pieces);
        let mut style = montage.project.clip(title).unwrap().style().clone();
        (style.pos_x, style.pos_y) = (-100.0, -320.0);
        style.set_scale_axes(200.0, 200.0);
        montage
            .project
            .set_clip_style(title, style, &Knowledge::default())
            .unwrap();
        let start = shoot(&montage, 0.0);
        let mut still = Montage {
            project: montage.project.clone(),
            ..montage
        };
        still.project.set_clip_physics(title, None).unwrap();
        let expected = shoot(&still, 0.0).tight();
        let pairs = start.tight().into_iter().zip(expected);
        let far = pairs.filter(|(a, b)| a.abs_diff(*b) > 40).count();
        // Край букв сглажен чуть иначе: рисует их другой путь.
        assert!(far < 400, "{pieces}: {far}");
        let (top, bottom) = lit_rows(&shoot(&montage, 4.5)).unwrap();
        assert!(top > 200 && bottom >= 356, "{pieces}: {top}..{bottom}");
    }
}

/// Кадр посередине падения не зависит от того, с какого места начали смотреть, и повторяется.
#[test]
fn the_same_moment_is_the_same_picture() {
    let mut montage = montage();
    put(
        &mut montage,
        ClipSpec::shape(Shape::new(ShapeKind::Star), range(0.0, 5.0)),
    );
    let one = shoot(&montage, 0.7).tight();
    assert!(one == shoot(&montage, 0.7).tight());
    assert!(one != shoot(&montage, 0.8).tight());
}
