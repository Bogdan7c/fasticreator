//! Снимок графики, содержимое которой падает вместе с монтажом вокруг неё.
//!
//! Мир у них один и доска с телами одна, а рисуется графика своим слоем: её эффекты, наложение и прозрачность остаются.
use super::{
    AfterEnd, MontagePlan, PlaybackBranch,
    track::{PlaybackClip, PlaybackTrack},
    wardrobe::{Dressed, Surroundings},
};
use crate::model::{
    project::{Clip, Joined, Surrounded},
    time::Time,
};
use std::sync::Arc;

pub(super) struct Inside {
    /// Клип графики без места в кадре: его уже учли детали.
    pub(super) holder: Clip,
    pub(super) content: Arc<Dressed>,
}

impl Inside {
    /// `whole` — монтаж вместе с деталями, уже с телами. `everyone` — все участники мира: поправили одного, и падение
    /// остальных стало другим.
    pub(super) fn of(
        joined: Joined,
        whole: &Surrounded,
        everyone: &[PlaybackClip],
        around: &Surroundings,
    ) -> Self {
        let mut inside = Surroundings::with_worlds(around.worlds.clone());
        inside.bodies = around.bodies.clone();
        let tracks = joined.tracks.iter().enumerate().map(|(height, track)| {
            let (project, neighbours) = (whole.project(), whole.tracks());
            PlaybackTrack::snapshot(project, track, height, neighbours, &inside, &[])
        });
        let view = whole.project().frame_of(whole.tracks());
        let ends = joined.tracks.iter().flat_map(|track| track.clips());
        let montage = MontagePlan {
            duration: ends.map(Clip::end).max().unwrap_or(Time::ZERO),
            frame: Some(view),
            after_end: AfterEnd::Empty,
            visual: PlaybackBranch {
                tracks: tracks.collect(),
            },
            audio: PlaybackBranch::default(),
            transitions: joined.transitions,
            view: Some(view),
            forces: everyone.to_vec(),
        };
        Self {
            holder: joined.holder,
            content: Arc::new(Dressed::still(montage)),
        }
    }
}
