//! Партитура, разложенная по узлам графа и по отсчётам: её читают и эталон, и видеокарта.
use super::{
    Score, Strike,
    track::{Accumulates, CHANGES_AT_ONCE, Segment, Track},
};
use crate::{
    graph::{CheckedGraph, NodeKey},
    node::{HitPort, Lasting},
    time::SampleRate,
    timing::Timing,
    wave::noise,
};
use property::Id;
use std::collections::HashSet;
use thiserror::Error;

/// Удар внутри блока. Удары идут по порядку: место в списке и есть их порядок, если отсчёт совпал. Тех, что
/// вытеснены на своём же отсчёте, здесь нет: их не слышно, и узнавать об этом узлу не нужно.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Отсчёт удара от начала блока; меньше нуля — удар был раньше и ещё звучит.
    pub offset: i32,
    /// Отсчёт, с которого удар уже не слышен.
    pub until: i32,
    /// Своё число у каждого удара: по нему звук ударов различается.
    pub seed: u32,
    pub strength: f32,
}

/// Партитура называет то, чего в графе нет.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ScoreError {
    #[error("the score moves node {0}, which is not in the graph")]
    UnknownNode(NodeKey),
    #[error("node {node} has no knob `{knob}`")]
    UnknownKnob { node: NodeKey, knob: Id },
    #[error("node {0} does not take strikes")]
    NoStrikes(NodeKey),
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
        Ok(())
    }
}

/// Удар на своём отсчёте.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Struck {
    id: u64,
    frame: i64,
    until: i64,
    strength: f32,
}

/// Партитура одного узла.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    key: NodeKey,
    knobs: Vec<Id>,
    /// Кривая каждой ручки по порядку ручек узла.
    tracks: Vec<Track>,
    /// Только те, что слышны хотя бы один отсчёт. На одном отсчёте их начинается не больше `most`.
    hits: Vec<Struck>,
    /// Сколько отсчётов слышен удар; `None` — всегда.
    reach: Option<i64>,
    most: usize,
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
            let mut part = Part {
                key: step.key,
                knobs: node.knobs().iter().map(|knob| knob.id()).collect(),
                tracks: tracks.collect(),
                hits: Vec::new(),
                reach: Some(0),
                most: 0,
            };
            if let Some(port) = node.hits() {
                let mut strikes = score.strikes.iter();
                let strikes = strikes.find(|strikes| strikes.node == step.key);
                part.strike(
                    port,
                    strikes.map_or(&[][..], |strikes| &strikes.list),
                    rate,
                    quiet,
                );
            }
            part
        });
        Self {
            rate,
            parts: parts.collect(),
        }
    }

    pub fn rate(&self) -> SampleRate {
        self.rate
    }

    /// Наибольшее значение ручки за всё звучание.
    pub fn peak(&self, node: NodeKey, knob: Id) -> f32 {
        let mut parts = self.parts.iter();
        let part = parts.find(|part| part.key == node);
        part.map_or(0.0, |part| part.peak(knob))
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

    pub(crate) fn hits(&self, step: usize, first: i64, frames: u32, hits: &mut Vec<Hit>) {
        let sounding = self.parts[step].sounding(first, frames).iter();
        hits.extend(sounding.map(|hit| Hit {
            offset: near(hit.frame - first),
            until: near(hit.until.saturating_sub(first)),
            seed: seed_of(hit.id),
            strength: hit.strength,
        }));
    }

    /// Длина блока с отсчёта `first`, не больше `wanted`, при которой его числа помещаются в таблицу шейдера.
    /// На звук деление не влияет.
    pub fn fitting_block(&self, timing: &Timing, first: i64, wanted: u32) -> u32 {
        let fits = |frames: u32| {
            let mut parts = self.parts.iter().zip(&timing.steps);
            parts.all(|(part, step)| part.fits(first - i64::from(step.shift), frames))
        };
        let mut frames = wanted;
        // Один отсчёт помещается всегда: разом звучит не больше ударов, чем узел объявил.
        while frames > 1 && !fits(frames) {
            frames /= 2;
        }
        frames
    }

    /// Новая партитура, которая с отсчёта `at` сменяет `before` без щелчка: ручки доходят до новых значений за
    /// `glide` отсчётов, фаза не рвётся, а удар, который уже прозвучал, второй раз не звучит. Прошлое старше
    /// отсчёта `kept_from` забывается.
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
            let mut part = Part {
                key: own.key,
                knobs: own.knobs.clone(),
                tracks: tracks.collect(),
                hits: Vec::new(),
                reach: own.reach,
                most: own.most,
            };
            let struck = old.hits.iter().filter(|hit| hit.frame < at);
            let struck: Vec<Struck> = struck
                .filter(|hit| hit.until > kept_from)
                .copied()
                .collect();
            let known: HashSet<u64> = struck.iter().map(|hit| hit.id).collect();
            let fresh = own.hits.iter();
            let fresh = fresh.filter(|hit| hit.frame >= at && !known.contains(&hit.id));
            part.hits = struck.into_iter().chain(fresh.copied()).collect();
            part.end_hits();
            part
        });
        Self {
            rate: self.rate,
            parts: parts.collect(),
        }
    }
}

impl Part {
    /// Удары, которые слышны на отсчётах `first..first + frames`.
    fn sounding(&self, first: i64, frames: u32) -> &[Struck] {
        let end = first + i64::from(frames);
        let begun = &self.hits[..self.hits.partition_point(|hit| hit.frame < end)];
        // Удары кончаются в том же порядке, в каком начались.
        &begun[begun.partition_point(|hit| hit.until <= first)..]
    }

    /// Помещаются ли числа этих отсчётов в таблицу шейдера.
    fn fits(&self, first: i64, frames: u32) -> bool {
        let mut curves = self.tracks.iter();
        curves.all(|track| track.changes(first, frames) <= CHANGES_AT_ONCE as usize)
            && self.sounding(first, frames).len() <= hits_at_once(self.most as u32) as usize
    }

    fn peak(&self, knob: Id) -> f32 {
        let at = self.knobs.iter().position(|known| *known == knob);
        at.map_or(0.0, |at| self.tracks[at].peak())
    }

    fn strike(&mut self, port: &HitPort, strikes: &[Strike], rate: SampleRate, quiet: f32) {
        self.most = port.most as usize;
        self.reach = match port.reach.lasting(rate, &|knob| self.peak(knob), quiet) {
            Lasting::Frames(frames) => Some(i64::try_from(frames).unwrap_or(i64::MAX)),
            Lasting::Endless => None,
        };
        let mut known = HashSet::new();
        let fresh = strikes.iter();
        // Сила, которая не число, звука не даёт, а повторный номер — тот же самый удар.
        let fresh = fresh.filter(|strike| strike.strength.is_finite() && known.insert(strike.id));
        self.hits = fresh
            .map(|strike| Struck {
                id: strike.id,
                frame: rate.frame_at(strike.at),
                until: i64::MAX,
                strength: strike.strength,
            })
            .collect();
        self.hits.sort_by_key(|hit| hit.frame);
        self.end_hits();
    }

    /// Решает, когда каждый удар замолкает: сам или вытесненный новыми. От нарезки на блоки это не зависит. Кто
    /// вытеснен на своём же отсчёте, пропадает совсем: остальных это не меняет.
    fn end_hits(&mut self) {
        for index in 0..self.hits.len() {
            let displaced = self.hits.get(index + self.most).map(|newer| newer.frame);
            let frame = self.hits[index].frame;
            let faded = self.reach.map(|reach| frame.saturating_add(reach));
            let ends = displaced.into_iter().chain(faded);
            self.hits[index].until = ends.min().unwrap_or(i64::MAX);
        }
        self.hits.retain(|hit| hit.until > hit.frame);
    }
}

/// Сколько ударов помещается в таблицу блока, если разом их звучит не больше `most`.
pub(crate) const fn hits_at_once(most: u32) -> u32 {
    most + CHANGES_AT_ONCE
}

/// Место удара рядом с блоком. Кто звучит дольше, чем помещается в 32 бита, звучит и до конца блока.
fn near(offset: i64) -> i32 {
    offset.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn seed_of(id: u64) -> u32 {
    let low = id as u32;
    let high = (id >> 32) as u32;
    noise(high, low).to_bits() ^ low.rotate_left(16) ^ high
}
