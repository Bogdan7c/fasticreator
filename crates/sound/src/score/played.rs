//! Партитура, разложенная по узлам графа и по отсчётам: её читают и эталон, и видеокарта.
use super::{
    Hit, Note, Score, SoundingNote, Strike,
    carried::Carrier,
    hits::HitPart,
    notes::NotePart,
    track::{Accumulates, CHANGES_AT_ONCE, Segment, Track},
};
use crate::{
    graph::{CheckedGraph, NodeKey},
    time::SampleRate,
    timing::Timing,
};
use property::Id;
use std::ops::RangeInclusive;
use thiserror::Error;

/// Партитура называет то, чего в графе нет.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ScoreError {
    #[error("the score moves node {0}, which is not in the graph")]
    UnknownNode(NodeKey),
    #[error("node {node} has no knob `{knob}`")]
    UnknownKnob { node: NodeKey, knob: Id },
    #[error("node {0} does not take strikes")]
    NoStrikes(NodeKey),
    #[error("node {0} does not play notes")]
    NoNotes(NodeKey),
}

impl Score {
    /// Есть ли в графе всё, о чём говорит партитура. Узел, от которого выход не зависит, в проверенный граф не
    /// попадает, поэтому сверяются с тем, что описал человек.
    pub fn check(&self, graph: &crate::graph::Graph) -> Result<(), ScoreError> {
        let node_of = |key: NodeKey| {
            let mut nodes = graph.nodes.iter();
            let known = nodes.find(|(known, _)| *known == key);
            known
                .map(|(_, node)| node)
                .ok_or(ScoreError::UnknownNode(key))
        };
        for curve in &self.automation {
            if node_of(curve.node)?.knob(curve.knob).is_none() {
                return Err(ScoreError::UnknownKnob {
                    node: curve.node,
                    knob: curve.knob,
                });
            }
        }
        for strikes in &self.strikes {
            if node_of(strikes.node)?.hits().is_none() {
                return Err(ScoreError::NoStrikes(strikes.node));
            }
        }
        for notes in &self.notes {
            if node_of(notes.node)?.notes().is_none() {
                return Err(ScoreError::NoNotes(notes.node));
            }
        }
        Ok(())
    }
}

/// Партитура одного узла.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    key: NodeKey,
    knobs: Vec<Id>,
    /// Кривая каждой ручки по порядку ручек узла.
    tracks: Vec<Track>,
    /// `None` — ударов узел не слышит.
    hits: Option<HitPart>,
    /// `None` — нот узел не играет.
    notes: Option<NotePart>,
    /// Сколько ударов и нот помещается в таблицу блока.
    room: [usize; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayedScore {
    rate: SampleRate,
    /// По порядку счёта узлов.
    parts: Vec<Part>,
}

impl PlayedScore {
    /// `quiet` — доля громкости, ниже которой звука уже не слышно.
    pub fn new(graph: &CheckedGraph, score: &Score, rate: SampleRate, quiet: f32) -> Self {
        let parts = graph.steps().iter().map(|step| {
            let node = &step.node;
            let tracks = node.knobs().iter().map(|knob| {
                let mut curves = score.automation.iter();
                let curve = curves.find(|curve| (curve.node, curve.knob) == (step.key, knob.id()));
                let points = curve.map_or(&[][..], |curve| &curve.points);
                let accumulates = if node.accumulates(knob.id()) {
                    Accumulates::Yes
                } else {
                    Accumulates::No
                };
                Track::new(knob, points, rate, accumulates)
            });
            let tracks: Vec<Track> = tracks.collect();
            let knobs: Vec<Id> = node.knobs().iter().map(|knob| knob.id()).collect();
            let carrier = Carrier {
                rate,
                quiet,
                knobs: &knobs,
                tracks: &tracks,
            };
            let hits = node.hits().map(|port| {
                let own = score.strikes.iter().filter(|own| own.node == step.key);
                let list: Vec<&Strike> = own.flat_map(|own| &own.list).collect();
                HitPart::new(port, list, &carrier)
            });
            let notes = node.notes().map(|port| {
                let own = score.notes.iter().filter(|notes| notes.node == step.key);
                let list: Vec<&Note> = own.flat_map(|notes| &notes.list).collect();
                NotePart::new(port, list, &carrier)
            });
            Part {
                key: step.key,
                hits,
                notes,
                room: [
                    node.hits()
                        .map_or(0, |port| hits_at_once(port.most) as usize),
                    node.notes()
                        .map_or(0, |port| notes_at_once(port.most) as usize),
                ],
                knobs,
                tracks,
            }
        });
        Self {
            rate,
            parts: parts.collect(),
        }
    }

    /// Голоса каждого узла по порядку счёта.
    pub(super) fn voices(
        &self,
    ) -> impl Iterator<Item = (NodeKey, Option<&HitPart>, Option<&NotePart>)> {
        let parts = self.parts.iter();
        parts.map(|part| (part.key, part.hits.as_ref(), part.notes.as_ref()))
    }

    pub fn rate(&self) -> SampleRate {
        self.rate
    }

    /// Наибольшее значение ручки за всё звучание.
    pub fn peak(&self, node: NodeKey, knob: Id) -> f32 {
        self.track(node, knob).map_or(0.0, Track::peak)
    }

    /// Наибольшее значение ручки на отсчётах `places`.
    pub fn peak_within(&self, node: NodeKey, knob: Id, places: &RangeInclusive<i64>) -> f32 {
        let track = self.track(node, knob);
        track.map_or(0.0, |track| track.peak_within(places))
    }

    fn track(&self, node: NodeKey, knob: Id) -> Option<&Track> {
        let part = self.parts.iter().find(|part| part.key == node)?;
        let at = part.knobs.iter().position(|known| *known == knob)?;
        part.tracks.get(at)
    }

    /// Куски кривой ручки для блока с отсчёта `first`. Дописываются в `segments`.
    pub(crate) fn segments(
        &self,
        (step, knob): (usize, usize),
        first: i64,
        frames: u32,
        segments: &mut Vec<Segment>,
    ) {
        self.parts[step].tracks[knob].segments(first, frames, segments);
    }

    /// Удары, которые узел слышит в блоке, и слова, которые они несут. Дописываются в конец.
    pub(crate) fn hits(
        &self,
        step: usize,
        first: i64,
        frames: u32,
        (hits, words): (&mut Vec<Hit>, &mut Vec<u32>),
    ) {
        if let Some(part) = &self.parts[step].hits {
            part.collect(first, frames, hits, words);
        }
    }

    /// Ноты, которые узел играет в блоке, и слова, которые они несут. Дописываются в конец.
    pub(crate) fn notes(
        &self,
        step: usize,
        first: i64,
        frames: u32,
        (notes, words): (&mut Vec<SoundingNote>, &mut Vec<u32>),
    ) {
        if let Some(part) = &self.parts[step].notes {
            part.collect(first, frames, notes, words);
        }
    }

    /// Длина блока с отсчёта `first`, не больше `wanted`, при которой его числа помещаются в таблицу шейдера.
    /// На звук деление не влияет.
    pub fn fitting_block(&self, timing: &Timing, first: i64, wanted: u32) -> u32 {
        let fits = |frames: u32| {
            let mut parts = self.parts.iter().zip(&timing.steps);
            parts.all(|(part, step)| part.fits(first - i64::from(step.shift), frames))
        };
        let mut frames = wanted;
        // Один отсчёт помещается всегда: разом звучит не больше ударов и нот, чем узел объявил.
        while frames > 1 && !fits(frames) {
            frames /= 2;
        }
        frames
    }

    /// Новая партитура, которая с отсчёта `at` сменяет `before` без щелчка: ручки доходят до новых значений за
    /// `glide` отсчётов, фаза не рвётся, изменившиеся ноты за столько же перетекают в новые, а удар, который уже
    /// прозвучал, второй раз не звучит. Прошлое старше отсчёта `kept_from` забывается.
    #[must_use]
    pub fn after(&self, before: &Self, at: i64, glide: u32, kept_from: i64) -> Self {
        let pairs = self.parts.iter().zip(&before.parts);
        let parts = pairs.map(|(own, old)| {
            let tracks = own.tracks.iter().zip(&old.tracks).map(|(own, old)| {
                if own.agrees_from(old, at) {
                    // Менять нечего: прошлое у кривых может быть разным, а звучало именно старое.
                    old.clone()
                } else {
                    own.after(old, at, glide, kept_from)
                }
            });
            let hits = own.hits.as_ref().zip(old.hits.as_ref());
            let notes = own.notes.as_ref().zip(old.notes.as_ref());
            Part {
                key: own.key,
                knobs: own.knobs.clone(),
                tracks: tracks.collect(),
                hits: hits.map(|(own, old)| own.after(old, at, kept_from)),
                notes: notes.map(|(own, old)| own.after(old, at, glide, kept_from)),
                room: own.room,
            }
        });
        Self {
            rate: self.rate,
            parts: parts.collect(),
        }
    }
}

impl Part {
    /// Помещаются ли числа этих отсчётов в таблицу шейдера.
    fn fits(&self, first: i64, frames: u32) -> bool {
        let mut curves = self.tracks.iter();
        let hits = self.hits.as_ref();
        let notes = self.notes.as_ref();
        curves.all(|track| track.changes(first, frames) <= CHANGES_AT_ONCE as usize)
            && hits.map_or(0, |part| part.sounding(first, frames)) <= self.room[0]
            && notes.map_or(0, |part| part.sounding(first, frames)) <= self.room[1]
    }
}

/// Сколько ударов помещается в таблицу блока, если разом их звучит не больше `most` и ещё столько же стихает.
pub(crate) const fn hits_at_once(most: u32) -> u32 {
    2 * most + CHANGES_AT_ONCE
}

/// То же для нот. После правки на ходу рядом с новыми стихают прежние, и мест вдвое больше.
pub(crate) const fn notes_at_once(most: u32) -> u32 {
    4 * most + CHANGES_AT_ONCE
}
