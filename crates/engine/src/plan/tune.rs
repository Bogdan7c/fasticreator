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
use sound::{Anchor, Beat, ProjectTime, TempoMap};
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
    pub(crate) fn player_in(project: &Project, sequence: SequenceId, clip: ClipId) -> Option<Self> {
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

    /// Самый ранний удар, нота которого в момент `at` ещё не отпущена: [`Self::let_go_after`] наоборот, по той же карте темпа. Темп по дороге
    /// меняется, поэтому длину ноты отсюда не вычитают, а ищут место, от которого до `at` ровно столько долей.
    pub fn held_since(&self, at: Time) -> Time {
        let end = ProjectTime::from_ticks(at.ticks());
        let start = match self.hits.length {
            Anchor::Time(length) => at.ticks().saturating_sub(length.ticks()),
            Anchor::Beat(length) => {
                let back = Beat::from_places(length.places().saturating_neg());
                let beat = self.map.beat_at(end).plus(back);
                self.map.time_of(beat).ticks()
            }
        };
        // Место в долях мельче тика, и округлять его надо в сторону прошлого.
        Time::from_ticks(start.saturating_sub(1))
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
    use crate::{
        model::time::TICKS_PER_SECOND,
        music_tests::{clip_named, opened},
        plan::PlaybackPlan,
    };
    use serde_json::json;
    use sound::{Meter, Tempo};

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

    /// Ноту держат три доли, а темп по дороге меняется дважды. Удар, найденный по концу ноты, — тот самый: ни один из более ранних до этого
    /// конца не доживает.
    #[test]
    fn the_earliest_held_strike_is_found_through_any_tempo() {
        let bpm = |bpm: f64| Tempo::from_bpm(bpm).unwrap();
        let map = TempoMap::steady(bpm(240.0), Meter::new(4, 4).unwrap());
        let map = map.with_tempo(Beat::new(4, 0, 1), bpm(15.0)).unwrap();
        let map = map.with_tempo(Beat::new(4, 1, 2), bpm(200.0)).unwrap();
        for length in [
            Anchor::Beat(Beat::new(3, 0, 1)),
            Anchor::Time(ProjectTime::from_ticks(TICKS_PER_SECOND)),
        ] {
            let hits = TunedHits {
                hits: Hits {
                    of: Vec::new(),
                    pitch: Some(60.0),
                    length,
                },
                map: map.clone(),
                tonic: 60.0,
            };
            for number in 0..200 {
                let strike = Time::from_ticks(TICKS_PER_SECOND * number / 40);
                let let_go = hits.let_go_after(strike);
                let found = hits.held_since(let_go);
                assert!(found <= strike, "{found:?} позже {strike:?}");
                // Тысячная доля секунды: дальше округляет сама карта.
                let earlier = Time::from_ticks(found.ticks() - TICKS_PER_SECOND / 1_000);
                assert!(hits.let_go_after(earlier) < let_go, "{strike:?}");
            }
        }
    }
}
