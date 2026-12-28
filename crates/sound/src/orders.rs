//! Числа к одному узлу на один блок: по ним считают и эталон, и видеокарта.
use crate::{
    block::Block,
    graph::{NodeKey, Step},
    score::{Hit, PlayedScore, Segment, SoundingNote},
    timing::StepTiming,
};
use std::ops::Range;

/// Задание узлу: блок, ручки, удары и ноты, всё в отсчётах этого блока. Больше исполнителю знать не нужно, кем бы он
/// ни был: шейдером, эталоном или инструментом в чужом процессе. Место хранится между блоками, поэтому после первых
/// блоков память не выделяется.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Orders {
    pub frames: u32,
    pub channels: u32,
    /// Частота в герцах.
    pub hertz: u32,
    /// Отсчёт проекта, который узел обрабатывает первым.
    pub first_frame: i64,
    /// Своё число у каждого узла графа: два одинаковых генератора шума звучат по-разному.
    pub seed: u32,
    /// Плавное начало, считая от первого отсчёта блока: место и длина.
    pub onset: (i32, u32),
    /// Куски кривых всех ручек подряд и место кусков каждой.
    pub segments: Vec<Segment>,
    pub knobs: Vec<Range<usize>>,
    pub hits: Vec<Hit>,
    /// Числа, которые удары несут с собой: у каждого удара одинаково много слов, подряд.
    pub hit_words: Vec<u32>,
    pub notes: Vec<SoundingNote>,
    /// То же у нот.
    pub note_words: Vec<u32>,
}

/// Узел графа вместе со своим временем и местом в порядке счёта.
#[derive(Clone, Copy)]
pub struct TimedStep<'a> {
    pub place: usize,
    pub step: &'a Step,
    pub timing: &'a StepTiming,
}

impl Orders {
    /// Заполняет задание для блока `block`.
    pub fn collect(&mut self, node: TimedStep<'_>, block: &Block, score: &PlayedScore) {
        self.frames = block.frames;
        self.channels = block.layout.channels() as u32;
        self.hertz = block.rate.hertz();
        self.first_frame = block.first_frame - i64::from(node.timing.shift);
        self.seed = seed_of(node.step.key);
        self.onset = (
            block.onset.relative_to(block.first_frame),
            block.onset.frames,
        );
        self.segments.clear();
        self.knobs.clear();
        self.hits.clear();
        self.hit_words.clear();
        self.notes.clear();
        self.note_words.clear();
        for knob in 0..node.step.node.knobs().len() {
            let from = self.segments.len();
            let place = (node.place, knob);
            score.segments(place, self.first_frame, self.frames, &mut self.segments);
            self.knobs.push(from..self.segments.len());
        }
        let (place, first) = (node.place, self.first_frame);
        let hits = (&mut self.hits, &mut self.hit_words);
        score.hits(place, first, self.frames, hits);
        let notes = (&mut self.notes, &mut self.note_words);
        score.notes(place, first, self.frames, notes);
    }

    /// Младшие 32 бита номера отсчёта проекта: таким его видит и шейдер.
    pub(crate) const fn moment(&self, frame: usize) -> u32 {
        (self.first_frame as u32).wrapping_add(frame as u32)
    }
}

fn seed_of(key: NodeKey) -> u32 {
    key.0.wrapping_add(1).wrapping_mul(0x9e37_79b9)
}

/// Место в кольце: где лежит отсчёт, с которого начинается блок.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub place: u32,
    /// Отсчётов в кольце.
    pub length: u32,
}

impl Cursor {
    /// Место зависит только от номера отсчёта, поэтому после прыжка пересчитывать нечего.
    pub fn of_frame(frame: i64, length: u32) -> Self {
        Self {
            place: frame.rem_euclid(i64::from(length.max(1))) as u32,
            length,
        }
    }

    /// Номер места, до которого от начала блока `frame` отсчётов.
    pub fn at(self, frame: i64) -> usize {
        (i64::from(self.place) + frame).rem_euclid(i64::from(self.length.max(1))) as usize
    }
}
