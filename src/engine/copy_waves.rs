//! Движения Animate, которые идут по копиям клипа, на языке движка.
use crate::model::{
    mask::MaskVector,
    motion::{Actor, MotionPlace, MoveOrder, Pose, Subject},
    project::{Clip, ClipSights},
    time::Time,
};
use media_engine::timeline::{CopyLook, CopyOrder, CopyWave};

/// Волны в момент монтажа `at`. `copies` — сколько копий, `wanted` — какие движения нужны.
pub(super) fn waves_at(
    clip: &Clip,
    at: Time,
    sights: &ClipSights,
    copies: u32,
    wanted: impl Fn(MotionPlace) -> bool,
) -> Vec<CopyWave> {
    let Some(subject) = clip.motion_subject() else {
        return Vec::new();
    };
    let local = clip.local_time(at);
    let actor = Actor::new(subject, sights.frame()).among(clip.crowd());
    let turns = clip
        .motions()
        .turns_at((local, clip.duration()), actor, copies, wanted);
    if turns.is_empty() {
        return Vec::new();
    }
    // Меры те же, что у движения целиком: титр ходит на доли кегля, всё остальное — на доли кадра.
    let measure = match (subject, clip.text_presentation()) {
        (Subject::Letters, Some(text)) => {
            let size = text.style_at(local).format.size;
            MaskVector::new(size, size)
        }
        _ => MaskVector::new(
            sights.frame().width() as f32,
            sights.frame().height() as f32,
        ),
    };
    // Клип повёрнут и увеличен, а движение идёт по экрану: сдвиг переводится в точки клипа.
    let shown = clip.shown_style_at(at, sights);
    let own = |x: f32, y: f32| {
        let by = MaskVector::new(x * measure.x, y * measure.y).times(0.01);
        let place = shown.untouched(shown.middle().plus(by));
        // Клип, сжатый в точку, мест в себе не различает.
        if place.is_finite() {
            place
        } else {
            MaskVector::ZERO
        }
    };
    // Сдвиг линеен: хватает перевести единицу каждой оси.
    let (across, down) = (own(1.0, 0.0), own(0.0, 1.0));
    turns
        .into_iter()
        .map(|turn| CopyWave {
            order: engine_order(turn.order),
            poses: turn
                .poses
                .iter()
                .map(|pose| engine_pose(pose, across, down))
                .collect(),
        })
        .collect()
}

fn engine_pose(pose: &Pose, across: MaskVector, down: MaskVector) -> CopyLook {
    let by = across.times(pose.x).plus(down.times(pose.y));
    CopyLook {
        offset: [by.x, by.y].map(f64::from),
        turn_degrees: f64::from(pose.rotation),
        size: f64::from(pose.scale) / 100.0,
        opacity: f64::from(pose.opacity) / 100.0,
    }
}

const fn engine_order(order: MoveOrder) -> CopyOrder {
    match order {
        MoveOrder::Forward => CopyOrder::Forward,
        MoveOrder::Backward => CopyOrder::Backward,
        MoveOrder::FromCenter => CopyOrder::FromCenter,
        MoveOrder::ToCenter => CopyOrder::ToCenter,
        MoveOrder::Random => CopyOrder::Random,
        MoveOrder::LeftToRight => CopyOrder::LeftToRight,
        MoveOrder::TopToBottom => CopyOrder::TopToBottom,
    }
}
