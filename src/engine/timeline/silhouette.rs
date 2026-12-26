//! Силуэт одного клипа: белое там, где он виден, на чёрном.
use super::{Materials, MontagePicture, SoundAutomation, Transitions, open_timeline};
use crate::{
    engine::{effect_permits::EffectPermits, plan::PlaybackPlan, shelves::Shelves},
    model::ids::MediaId,
};
use media_engine::timeline::{LayerMatte, MatteReading, Timeline, VisualClip, VisualTrack};
use std::{collections::HashSet, sync::Arc};

/// `plan` — снимок голого клипа (`Project::bare`): верхняя дорожка — он сам, нижняя — белый лист, который он вырезает.
/// Снятое видео не читается: его форму дают маски. `None` — своей формы у клипа нет.
pub(in crate::engine) fn silhouette_timeline(
    plan: &PlaybackPlan,
    offline: &HashSet<MediaId>,
    shelves: &Shelves,
    permits: &EffectPermits,
) -> Option<Timeline> {
    let automation = SoundAutomation::default();
    let materials = Materials::new(plan, offline, &automation, shelves, permits);
    let transitions = Transitions::new(plan.montage());
    let picture = MontagePicture::new(plan.montage(), &materials, &transitions);
    let mut clips = picture.tracks_from_below().flat_map(|track| track.clips());
    let (sheet, own) = (clips.next()?, clips.next()?);
    let cutter = VisualTrack {
        clips: vec![picture.form(own)?],
        transitions: Vec::new(),
    };
    let sheet = VisualClip {
        matte: Some(Arc::new(LayerMatte {
            tracks: vec![cutter],
            reading: MatteReading::Shape,
            is_inverted: false,
        })),
        ..picture.uncut_clip(sheet)?
    };
    Some(Timeline {
        visual_tracks: vec![VisualTrack {
            clips: vec![sheet],
            transitions: Vec::new(),
        }],
        ..open_timeline(plan, &materials)
    })
}
