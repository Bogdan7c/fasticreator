//! Что играет клип с инструментом, разложенное по монтажу.
//!
//! Места нот зависят от паттерна и темпа, а их знает только проект. Проекта у плана нет, поэтому он уносит готовое.
use super::track::PlaybackClip;
use crate::model::{
    ids::{ClipId, PatternId},
    knowledge::Knowledge,
    pattern::Expression,
    performance::{Hits, Performance, Plays},
    project::{Clip, PlayedNote, Project, SequenceId},
    time::Time,
};
use sound::{Anchor, ProjectTime, TempoMap};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub enum Tune {
    Notes(TunedPattern),
    Hits(TunedHits),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TunedPattern {
    pub pattern: PatternId,
    /// Где на монтаже первая доля паттерна. По ней узнают половины разрезанного клипа.
    pub begins: Time,
    /// По порядку звучания.
    pub notes: Vec<TunedNote>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TunedNote {
    pub played: PlayedNote,
    pub pitch: f32,
    pub strength: f32,
    pub expression: Expression,
}

/// Ответ инструмента на удары. Сами удары считает физика, и к сборке плана их ещё нет.
#[derive(Debug, Clone, PartialEq)]
pub struct TunedHits {
    hits: Hits,
    map: TempoMap,
    tonic: f32,
}

impl Tune {
    /// `None` — клип не инструмент.
    pub(super) fn of(project: &Project, clip: &Clip) -> Option<Arc<Self>> {
        let tune = match clip.performance()?.plays() {
            Plays::Pattern { pattern, .. } => Self::Notes(TunedPattern {
                pattern: *pattern,
                begins: clip.timeline_time_of(Performance::ORIGIN),
                notes: notes_of(project, clip),
            }),
            Plays::Hits(hits) => Self::Hits(TunedHits {
                hits: hits.clone(),
                map: project.music().map(),
                tonic: project.music().key.middle_tonic(),
            }),
        };
        Some(Arc::new(tune))
    }
}

impl PlaybackClip {
    /// Клип с инструментом отдельно от своего монтажа. `None` — такого клипа там нет.
    pub(in crate::engine) fn player_in(
        project: &Project,
        sequence: SequenceId,
        clip: ClipId,
    ) -> Option<Self> {
        let montage = project.montage(sequence)?;
        let tracks = montage.tracks();
        tracks.iter().find_map(|track| {
            let own = track.clips().iter().find(|own| own.id() == clip)?;
            Some(Self::alone(
                project,
                track,
                tracks,
                own,
                &Knowledge::default(),
            ))
        })
    }
}

fn notes_of(project: &Project, clip: &Clip) -> Vec<TunedNote> {
    let Some(placing) = project.placing(clip) else {
        return Vec::new();
    };
    let player = clip.performance().map(Performance::instrument);
    let mut parts = placing.pattern().parts();
    let part = parts.find(|(instrument, _)| Some(*instrument) == player);
    let Some((_, part)) = part else {
        return Vec::new();
    };
    let played = placing.played().into_iter();
    played
        .filter_map(|played| {
            let note = part.get(played.note)?;
            Some(TunedNote {
                pitch: note.pitch,
                strength: note.strength,
                expression: note.expression.clone(),
                played,
            })
        })
        .collect()
}

impl TunedHits {
    /// Клипы, чьи столкновения слышны.
    pub fn of(&self) -> &[ClipId] {
        &self.hits.of
    }

    /// Высота, которую назвал человек.
    pub const fn pitch(&self) -> Option<f32> {
        self.hits.pitch
    }

    /// Высота для инструмента, у которого своей высоты удара нет.
    pub const fn tonic(&self) -> f32 {
        self.tonic
    }

    /// Когда отпустить ноту, которой ответили на удар.
    pub fn let_go_after(&self, strike: Time) -> Time {
        let at = ProjectTime::from_ticks(strike.ticks());
        let end = match self.hits.length {
            Anchor::Time(length) => at.ticks().saturating_add(length.ticks()),
            Anchor::Beat(length) => {
                let beat = self.map.beat_at(at).plus(length);
                self.map.time_of(beat).ticks()
            }
        };
        Time::from_ticks(end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{
        music_tests::{clip_named, opened},
        plan::PlaybackPlan,
    };
    use serde_json::json;

    /// По описанию клипа узнают закреплённую физику: у клипа без инструмента оно такое же, как до появления нот.
    #[test]
    fn a_clip_without_an_instrument_is_described_as_before() {
        let project = opened(json!([
            {"op": "clip.connect", "input": {"new": {
                "name": "Круг", "content": {"shape": {"kind": "ellipse"}},
                "timeline": {"start": "0s", "end": "1s"}}}},
            {"op": "instrument.place", "input": {"new": {
                "name": "Ветер", "sound": {"name": "wind"},
                "timeline": {"start": "0s", "end": "1s"}}}},
        ]));
        let plan = PlaybackPlan::snapshot(&project).unwrap();
        let described = |name: &str| {
            let id = clip_named(&project, name);
            let clip = plan.montage().clips().find(|clip| clip.id() == id);
            format!("{:?}", clip.unwrap())
        };
        let plain = described("Круг");
        assert!(plain.starts_with("PlaybackClip { clip: Clip {"));
        assert!(
            plain.ends_with("inside: None, wardrobe: None, card: None }"),
            "{plain}"
        );
        assert!(described("Ветер").contains("card: None, tune: "));
    }
}
