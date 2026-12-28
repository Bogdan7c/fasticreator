//! Процессорный эталон графа: те же узлы, та же таблица чисел и тот же порядок действий, что у шейдеров.
//!
//! Нужен трижды: по нему проверяют видеокарту, он подхватывает звук, когда она опоздала, и он же считает граф
//! там, где видеокарты нет вовсе. Вся память занимается при создании: дальше блоки считаются без выделений.
mod kernels;
#[cfg(test)]
mod tests;

pub(crate) use kernels::KernelKind;

use crate::{
    block::{Block, risen},
    graph::{CheckedGraph, NodeKey, Source, Wire},
    node::{Memory, Node, NodeKind},
    orders::{Cursor, Orders, TimedStep},
    score::PlayedScore,
    timing::{StepTiming, Timing, memory_length},
};
use kernels::{Kept, MOST_MEMORIES, Work};
use std::sync::Arc;
use thiserror::Error;

/// Входов у узла не больше: столько же разрешает описание.
const MOST_INPUTS: usize = 8;

/// Узел есть только в виде шейдера.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("node {0} has no processor version")]
pub struct NoReference(pub NodeKey);

/// Звук, который помнят по кругу. Каналы вперемежку, а линии памяти узла — по порядку внутри каждого отсчёта.
#[derive(Clone, Debug)]
struct Ring {
    samples: Vec<f32>,
    length: u32,
    lanes: usize,
}

impl Ring {
    fn new(length: u32, lanes: usize, channels: usize) -> Self {
        Self {
            samples: vec![0.0; length as usize * lanes * channels],
            length,
            lanes,
        }
    }

    fn store(&mut self, first_frame: i64, sound: &[f32], channels: usize) {
        let cursor = Cursor::of_frame(first_frame, self.length);
        for (frame, samples) in (0..).zip(sound.chunks_exact(channels)) {
            let at = cursor.at(frame) * channels;
            self.samples[at..at + channels].copy_from_slice(samples);
        }
    }
}

/// Граф, который считает процессор.
pub struct Machine {
    graph: Arc<CheckedGraph>,
    timing: Timing,
    channels: usize,
    longest_block: u32,
    entry: Ring,
    /// Прошлое каждого узла.
    rings: Vec<Ring>,
    /// Память каждого узла по порядку её описания.
    memories: Vec<Vec<Ring>>,
    orders: Orders,
    /// Ответ узла, который сейчас считается.
    fresh: Vec<f32>,
}

impl Machine {
    /// `longest_block` — длиннее этого блоков не попросят.
    pub fn new(
        graph: Arc<CheckedGraph>,
        timing: Timing,
        channels: u16,
        longest_block: u32,
    ) -> Result<Self, NoReference> {
        let mut steps = graph.steps().iter();
        if let Some(step) = steps.find(|step| !step.node.has_reference()) {
            return Err(NoReference(step.key));
        }
        let longest_block = longest_block.min(timing.longest_block);
        let channels = usize::from(channels.max(1));
        let ring = |source| {
            let length = timing.ring_length(&graph, source, longest_block);
            Ring::new(length, 1, channels)
        };
        let memory_of = |node: &Node, memory: &Memory| {
            let length = memory_length(&memory.shape, node, timing.rate, longest_block);
            Ring::new(length, memory.lanes as usize, channels)
        };
        let memories = graph.steps().iter().map(|step| {
            let own = step.node.memories().iter();
            own.map(|memory| memory_of(&step.node, memory)).collect()
        });
        Ok(Self {
            entry: ring(Source::Entry),
            rings: (0..graph.steps().len())
                .map(|place| ring(Source::Step(place)))
                .collect(),
            memories: memories.collect(),
            orders: Orders::default(),
            fresh: vec![0.0; longest_block as usize * channels],
            channels,
            longest_block,
            timing,
            graph,
        })
    }

    pub fn timing(&self) -> &Timing {
        &self.timing
    }

    /// Забывает всё, что звучало: следующий блок начинает с тишины.
    pub fn reset(&mut self) {
        let memories = self.memories.iter_mut().flatten();
        let rings = self.rings.iter_mut().chain(memories);
        for ring in rings.chain([&mut self.entry]) {
            ring.samples.fill(0.0);
        }
    }

    /// Считает отсчёты с места `block.first_frame`. `entry` — звук снаружи, `told` — ответ; оба вперемежку по
    /// каналам. Длинный блок делится на части сам: на звук это не влияет.
    pub fn process(&mut self, block: &Block, score: &PlayedScore, entry: &[f32], told: &mut [f32]) {
        let mut done = 0;
        while done < block.frames {
            let part = Block {
                first_frame: block.first_frame + i64::from(done),
                frames: (block.frames - done).min(self.longest_block),
                ..*block
            };
            let from = done as usize * self.channels;
            let places = from..from + part.frames as usize * self.channels;
            self.part(&part, score, &entry[places.clone()], &mut told[places]);
            done += part.frames;
        }
    }

    fn part(&mut self, block: &Block, score: &PlayedScore, entry: &[f32], told: &mut [f32]) {
        let channels = self.channels;
        self.entry.store(block.first_frame, entry, channels);
        for (place, (step, timing)) in self
            .graph
            .steps()
            .iter()
            .zip(&self.timing.steps)
            .enumerate()
        {
            let node = TimedStep {
                place,
                step,
                timing,
            };
            self.orders.collect(node, block, score);
            let mut inputs = [None; MOST_INPUTS];
            for (index, (input, wire)) in inputs.iter_mut().zip(&step.wires).enumerate() {
                *input = wire.map(|wire| {
                    let ring = match wire.source {
                        Source::Entry => &self.entry,
                        Source::Step(place) => &self.rings[place],
                    };
                    let cursor = input_cursor(block, timing, index, ring.length);
                    (&ring.samples[..], cursor)
                });
            }
            let fresh = &mut self.fresh[..block.samples()];
            let mut memories: [Kept<'_>; MOST_MEMORIES] = Default::default();
            for (kept, ring) in memories.iter_mut().zip(&mut self.memories[place]) {
                *kept = Kept {
                    cursor: Cursor::of_frame(block.first_frame, ring.length),
                    lanes: ring.lanes,
                    channels,
                    samples: &mut ring.samples,
                };
            }
            let mut work = Work {
                orders: &self.orders,
                channels,
                inputs,
                memories,
                told: fresh,
            };
            if let Some(kernel) = step.node.kernel() {
                kernel.run(&mut work);
            }
            let (at, length) = self.orders.onset;
            if step.node.kind() == NodeKind::Generator && length > 0 {
                for (frame, samples) in (0..).zip(fresh.chunks_exact_mut(channels)) {
                    let share = risen(frame, at, length);
                    samples.iter_mut().for_each(|sample| *sample *= share);
                }
            }
            self.rings[place].store(block.first_frame, fresh, channels);
            if place == self.graph.exit() {
                told.copy_from_slice(fresh);
            }
        }
    }
}

/// Где в кольце источника лежит отсчёт, который узел прочитает первым.
pub fn input_cursor(block: &Block, timing: &StepTiming, input: usize, length: u32) -> Cursor {
    Cursor::of_frame(block.first_frame - i64::from(timing.delays[input]), length)
}

/// Все провода узла вместе с их местом среди входов.
pub fn linked_inputs(wires: &[Option<Wire>]) -> impl Iterator<Item = (usize, Wire)> + '_ {
    let wires = wires.iter().enumerate();
    wires.filter_map(|(index, wire)| Some((index, (*wire)?)))
}
