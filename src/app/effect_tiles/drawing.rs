//! Монтаж для плитки рисунка: сама графика на ровном сером. На нём видно и белый логотип, и чёрный.
use super::Shelf;
use crate::{
    engine::{
        automation::SoundAutomation, build_timeline, effect_permits::EffectPermits,
        plan::PlaybackPlan,
    },
    model::{
        ids::CompoundId,
        project::{ClipSpec, MediaPlace, NewTrackPlace, Project, SequenceId, Track},
        settings::FrameSize,
        shape::{Shape, ShapeEdit, ShapeKind, ShapeKnob},
        time::{Time, TimeRange},
    },
};
use media_engine::timeline::Timeline;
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
    let mut stage = shelf
        .document
        .opened_at(SequenceId::Compound(compound))
        .ok()?;
    let length = stage.compound(compound)?.length();
    let span = TimeRange::new(Time::ZERO, length).ok()?;
    let frame = stage.settings().frame_size();
    fill_the_frame(&mut stage, compound, frame);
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
    let beneath = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    stage
        .insert_media(ClipSpec::shape(backdrop, span), beneath)
        .ok()?;
    let plan = PlaybackPlan::snapshot(&stage).ok()?;
    Some(build_timeline(
        &plan,
        &HashSet::new(),
        &SoundAutomation::default(),
        shelf.shelves,
        permits,
    ))
}

/// Увеличивает рисунок до размера плитки: в кадре вокруг него обычно много пустого места.
fn fill_the_frame(stage: &mut Project, compound: CompoundId, frame: FrameSize) {
    let Some(area) = stage.drawing_area(compound) else {
        return;
    };
    let room = |side: u32, own: f32| side as f32 * FILLED / own.max(1.0);
    let grown = room(frame.width(), area.size.x).min(room(frame.height(), area.size.y));
    let parts = stage.tracks().iter().flat_map(Track::clips);
    let parts: Vec<_> = parts
        .map(|clip| (clip.id(), clip.style().clone()))
        .collect();
    for (clip, mut style) in parts {
        style.pos_x = (style.pos_x - area.center.x) * grown;
        style.pos_y = (style.pos_y - area.center.y) * grown;
        let (across, down) = (style.scale_x() * grown, style.scale_y() * grown);
        style.set_scale_axes(across, down);
        if let Err(error) = stage.set_clip_style(clip, style) {
            // Запертую деталь не подвинуть: на плитке она останется, где была.
            eprintln!("drawing tile: {error:?}");
        }
    }
}
