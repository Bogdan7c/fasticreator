//! Монтаж для плитки рисунка или шаблона: сама графика на ровном сером. На нём видно и белый логотип, и чёрный.
use super::Shelf;
use crate::model::knowledge::Knowledge;
use crate::{
    engine::{
        automation::SoundAutomation, build_timeline, effect_permits::EffectPermits,
        plan::PlaybackPlan, to_media_time,
    },
    model::{
        ids::CompoundId,
        project::{ClipSpec, Project},
        shape::{Shape, ShapeEdit, ShapeKind, ShapeKnob},
        time::{Time, TimeRange},
    },
};
use media_engine::{time::MediaTime, timeline::Timeline};
use property::KnobValue;
use std::collections::HashSet;

/// Какую часть плитки занимает рисунок.
const FILLED: f32 = 0.8;

/// `None` — такого составного клипа в проекте уже нет или показать в нём нечего.
pub(super) fn timeline_of(
    shelf: &Shelf<'_>,
    compound: CompoundId,
    permits: &EffectPermits,
) -> Option<Timeline> {
    let close = (shelf.tile, FILLED);
    let stage = shelf
        .document
        .drawing_close_up(compound, close, &Knowledge::default())?;
    let length = stage.compound(compound)?.length();
    let span = TimeRange::new(Time::ZERO, length).ok()?;
    on_ground(stage, span, shelf, permits)
}

/// Шаблон крупным планом и момент, когда его видно: в начале он ещё только появляется.
pub(super) fn template_timeline(
    shelf: &Shelf<'_>,
    template: &Project,
    permits: &EffectPermits,
) -> Option<(Timeline, MediaTime)> {
    let stage = template.graphic_close_up((shelf.tile, FILLED), &Knowledge::default());
    let length = stage.content_duration();
    let span = TimeRange::new(Time::ZERO, length).ok()?;
    let timeline = on_ground(stage, span, shelf, permits)?;
    let middle = Time::from_ticks(length.ticks() / 2);
    Some((timeline, to_media_time(middle)))
}

/// Монтаж `stage` на ровном сером.
fn on_ground(
    stage: Project,
    span: TimeRange,
    shelf: &Shelf<'_>,
    permits: &EffectPermits,
) -> Option<Timeline> {
    let frame = shelf.tile;
    let mut backdrop = Shape::new(ShapeKind::Rectangle);
    let ground = shelf.ground.to_srgba_unmultiplied();
    let ground = ground.map(|part| f32::from(part) / 255.0);
    backdrop.edit(ShapeEdit::Values(
        [
            (ShapeKnob::Width.id(), (frame.width() as f32).into()),
            (ShapeKnob::Height.id(), (frame.height() as f32).into()),
            (ShapeKnob::FillColor.id(), KnobValue::Color(ground)),
        ]
        .into(),
    ));
    let stage = stage.laid_on(ClipSpec::shape(backdrop, span)).ok()?;
    let plan = PlaybackPlan::snapshot(&stage).ok()?;
    Some(build_timeline(
        &plan,
        &HashSet::new(),
        &SoundAutomation::default(),
        shelf.shelves,
        permits,
    ))
}
