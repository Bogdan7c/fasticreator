//! Общее у проверок звука: сыграть граф эталоном и измерить то, что слышно.
#![allow(
    dead_code,
    clippy::unwrap_used,
    reason = "каждая проверка берёт отсюда своё, а отказ в проверке — это её провал"
)]
use sound::*;
use std::{f64::consts::TAU, sync::Arc};

pub const RATE: u32 = 48_000;
/// Тише этого звука уже не слышно: −80 дБ.
pub const QUIET: f32 = 1e-4;
pub const LONGEST: u32 = 1024;

pub fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

pub fn node(name: &str) -> Node {
    built_in_node(id(name)).unwrap().clone()
}

pub fn link(from: Origin, to: u32, port: &str) -> Link {
    Link {
        from,
        to: NodeKey(to),
        port: id(port),
        passage: Passage::Instant,
    }
}

pub const fn of(key: u32) -> Origin {
    Origin::Node(NodeKey(key))
}

/// Узлы нумеруются с единицы по порядку, выход — последний.
pub fn graph(nodes: Vec<Node>, links: Vec<Link>) -> Graph {
    let exit = NodeKey(nodes.len() as u32);
    Graph {
        nodes: (1..).map(NodeKey).zip(nodes).collect(),
        links,
        exit,
    }
}

/// Один узел. Все входы эффекта слышат то, что пришло снаружи.
pub fn alone(name: &str) -> Graph {
    let node = node(name);
    let ports: Vec<Id> = node.inputs().iter().map(|port| port.id).collect();
    let links = ports.into_iter().map(|port| Link {
        port,
        ..link(Origin::Entry, 1, "input")
    });
    graph(vec![node], links.collect())
}

pub const KEY: NodeKey = NodeKey(1);

/// Момент проекта в секундах.
pub fn at(seconds: f64) -> ProjectTime {
    ProjectTime::from_ticks((seconds * TICKS_PER_SECOND as f64).round() as i64)
}

/// Нота с начала до отпускания, в секундах.
pub fn note(number: u64, from: f64, to: f64, pitch: f32) -> Note {
    Note::new(NoteId::once(number), at(from), at(to), Pitch(pitch))
}

pub fn strike(number: u64, moment: f64) -> Strike {
    Strike {
        id: number,
        at: at(moment),
        strength: 1.0,
    }
}

pub fn point(moment: f64, value: f32, course: Course) -> Point {
    Point {
        at: at(moment),
        value,
        course,
    }
}

pub trait Knobs: Sized {
    /// Ручки единственного узла.
    fn set(self, knobs: &[(&str, f32)]) -> Self;
}

impl Knobs for Score {
    fn set(self, knobs: &[(&str, f32)]) -> Self {
        let mut score = self;
        for (knob, value) in knobs {
            score = score.with_knob(KEY, id(knob), *value);
        }
        score
    }
}

pub const SILENCE: fn(i64, usize) -> f32 = |_, _| 0.0;

/// Предсказуемый шум вполголоса, у каналов разный.
pub fn hiss(frame: i64, channel: usize) -> f32 {
    let mut mixed = (frame as u32).wrapping_mul(0x9e37_79b9) ^ ((channel as u32 + 1) << 20);
    mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x2c1b_3c6d);
    mixed ^= mixed >> 13;
    (mixed >> 8) as f32 / 16_777_216.0 * 0.5 - 0.25
}

/// Синус этой частоты и громкости.
pub fn tone(hertz: f64, loudness: f64, rate: u32) -> impl Fn(i64, usize) -> f32 {
    move |frame, _| ((frame as f64 * hertz / f64::from(rate) * TAU).sin() * loudness) as f32
}

/// Стерео, как оно вышло из графа.
#[derive(Clone)]
pub struct Sound {
    pub frames: Vec<[f32; 2]>,
    pub rate: u32,
}

/// Граф с партитурой, готовый звучать.
pub struct Player {
    machine: Machine,
    pub score: PlayedScore,
    rate: u32,
}

impl Player {
    pub fn new(graph: &Graph, score: &Score, rate: u32) -> Self {
        score.check(graph).unwrap();
        let checked = Arc::new(graph.check().unwrap());
        let sample_rate = SampleRate::new(rate).unwrap();
        let played = PlayedScore::new(&checked, score, sample_rate, QUIET);
        let request = TimingRequest {
            rate: sample_rate,
            channels: 2,
            shortest_block: 64,
            quiet: QUIET,
            peaks: &|key, knob| played.peak(key, knob),
        };
        let timing = Timing::measure(&checked, &request).unwrap();
        Self {
            machine: Machine::new(checked, timing, 2, LONGEST).unwrap(),
            score: played,
            rate,
        }
    }

    pub fn timing(&self) -> &Timing {
        self.machine.timing()
    }

    pub fn reset(&mut self) {
        self.machine.reset();
    }

    /// Звук отсчётов `first..first + frames`, посчитанный блоками указанной длины по кругу.
    pub fn play(
        &mut self,
        first: i64,
        frames: usize,
        blocks: &[u32],
        entry: impl Fn(i64, usize) -> f32,
    ) -> Sound {
        let mut heard = Vec::with_capacity(frames);
        let mut sizes = blocks.iter().cycle();
        while heard.len() < frames {
            let left = u32::try_from(frames - heard.len()).unwrap();
            let block = Block {
                first_frame: first + heard.len() as i64,
                frames: (*sizes.next().unwrap()).min(left),
                rate: SampleRate::new(self.rate).unwrap(),
                layout: Layout::interleaved(2),
                direction: Direction::Forward,
                generation: Generation::default(),
                onset: Onset::default(),
            };
            let sound = block.places();
            let sound = sound.flat_map(|frame| [entry(frame, 0), entry(frame, 1)]);
            let sound: Vec<f32> = sound.collect();
            let mut told = vec![0.0; block.samples()];
            self.machine.process(&block, &self.score, &sound, &mut told);
            heard.extend_from_slice(told.as_chunks::<2>().0);
        }
        Sound {
            frames: heard,
            rate: self.rate,
        }
    }
}

/// Звук графа в раскладке на `channels` каналов, вперемежку. Отказ — если узел такой раскладки не понимает.
pub fn heard_in(
    channels: u16,
    graph: &Graph,
    score: &Score,
    frames: u32,
    entry: impl Fn(i64, usize) -> f32,
) -> Result<Vec<f32>, TimingError> {
    let checked = Arc::new(graph.check().unwrap());
    let rate = SampleRate::new(RATE).unwrap();
    let played = PlayedScore::new(&checked, score, rate, QUIET);
    let request = TimingRequest {
        rate,
        channels,
        shortest_block: 64,
        quiet: QUIET,
        peaks: &|key, knob| played.peak(key, knob),
    };
    let timing = Timing::measure(&checked, &request)?;
    let mut machine = Machine::new(checked, timing, channels, LONGEST).unwrap();
    let block = Block {
        first_frame: 0,
        frames,
        rate,
        layout: Layout::interleaved(channels),
        direction: Direction::Forward,
        generation: Generation::default(),
        onset: Onset::default(),
    };
    let places = block.places();
    let sound = places.flat_map(|frame| (0..usize::from(channels)).map(move |own| (frame, own)));
    let sound: Vec<f32> = sound.map(|(frame, own)| entry(frame, own)).collect();
    let mut told = vec![0.0; block.samples()];
    machine.process(&block, &played, &sound, &mut told);
    Ok(told)
}

/// Звук графа с начала проекта.
pub fn heard(graph: &Graph, score: &Score, seconds: f64, rate: u32) -> Sound {
    heard_with(graph, score, seconds, rate, SILENCE)
}

pub fn heard_with(
    graph: &Graph,
    score: &Score,
    seconds: f64,
    rate: u32,
    entry: impl Fn(i64, usize) -> f32,
) -> Sound {
    let frames = (seconds * f64::from(rate)) as usize;
    Player::new(graph, score, rate).play(0, frames, &[LONGEST], entry)
}

pub fn decibels(ratio: f64) -> f64 {
    20.0 * ratio.max(1e-12).log10()
}

impl Sound {
    pub fn part(&self, from: f64, to: f64) -> Self {
        let place = |seconds: f64| {
            ((seconds * f64::from(self.rate)).round() as usize).min(self.frames.len())
        };
        Self {
            frames: self.frames[place(from)..place(to)].to_vec(),
            rate: self.rate,
        }
    }

    pub fn channel(&self, channel: usize) -> Vec<f64> {
        let frames = self.frames.iter();
        frames.map(|frame| f64::from(frame[channel])).collect()
    }

    pub fn middle(&self) -> Vec<f64> {
        let frames = self.frames.iter();
        frames
            .map(|frame| f64::from(frame[0] + frame[1]) * 0.5)
            .collect()
    }

    pub fn peak(&self) -> f64 {
        let samples = self.frames.iter().flatten();
        samples.fold(0.0, |top, sample| top.max(f64::from(sample.abs())))
    }

    pub fn loudness(&self) -> f64 {
        let samples = self.frames.iter().flatten();
        let sum: f64 = samples.map(|sample| f64::from(*sample).powi(2)).sum();
        (sum / (2.0 * self.frames.len().max(1) as f64)).sqrt()
    }

    pub fn loudness_db(&self) -> f64 {
        decibels(self.loudness())
    }

    pub fn is_finite(&self) -> bool {
        self.frames
            .iter()
            .flatten()
            .all(|sample| sample.is_finite())
    }

    pub fn spectrum(&self) -> Spectrum {
        Spectrum::of(&self.middle(), self.rate)
    }

    /// Самое большое расхождение с другим звуком той же длины.
    pub fn apart(&self, other: &Self) -> f32 {
        assert_eq!(self.frames.len(), other.frames.len());
        let pairs = self
            .frames
            .iter()
            .flatten()
            .zip(other.frames.iter().flatten());
        pairs.fold(0.0, |worst, (one, other)| worst.max((one - other).abs()))
    }
}

/// Громкость каждой частоты: полный синус даёт на своей частоте единицу.
pub struct Spectrum {
    pub loudness: Vec<f64>,
    pub hertz_a_step: f64,
}

impl Spectrum {
    pub fn of(samples: &[f64], rate: u32) -> Self {
        let size = samples.len().next_power_of_two();
        let mut wave = vec![[0.0f64; 2]; size];
        let length = samples.len() as f64;
        // Окно Блэкмана — Харриса: чужие частоты под ним тише −92 дБ.
        for (index, sample) in samples.iter().enumerate() {
            let turn = index as f64 / length * TAU;
            let window = 0.358_75 - 0.488_29 * turn.cos() + 0.141_28 * (2.0 * turn).cos()
                - 0.011_68 * (3.0 * turn).cos();
            wave[index][0] = sample * window;
        }
        transform(&mut wave);
        let full = length * 0.358_75 / 2.0;
        let half = wave[..size / 2].iter();
        Self {
            loudness: half
                .map(|[real, imaginary]| real.hypot(*imaginary) / full)
                .collect(),
            hertz_a_step: f64::from(rate) / size as f64,
        }
    }

    /// Самая громкая частота в этих пределах.
    pub fn loudest(&self, from: f64, to: f64) -> (f64, f64) {
        let step = |hertz: f64| (hertz / self.hertz_a_step) as usize;
        let range = step(from).max(1)..step(to).min(self.loudness.len() - 1);
        let top = range.max_by(|one, other| self.loudness[*one].total_cmp(&self.loudness[*other]));
        let top = top.unwrap();
        let [before, own, after] =
            [top - 1, top, top + 1].map(|at| self.loudness[at].max(1e-15).ln());
        // Вершина между шагами: по трём точкам проводят параболу.
        let shift = 0.5 * (before - after) / (before - 2.0 * own + after);
        let height = (own - 0.25 * (before - after) * shift).exp();
        ((top as f64 + shift) * self.hertz_a_step, height)
    }

    /// Громкость всего, что лежит в этих пределах, вместе.
    pub fn band(&self, from: f64, to: f64) -> f64 {
        let step = |hertz: f64| ((hertz / self.hertz_a_step) as usize).min(self.loudness.len());
        let own = &self.loudness[step(from)..step(to)];
        own.iter()
            .map(|loudness| loudness * loudness)
            .sum::<f64>()
            .sqrt()
    }
}

/// Быстрое преобразование Фурье на месте; длина — степень двух.
fn transform(wave: &mut [[f64; 2]]) {
    let size = wave.len();
    let shift = usize::BITS - size.trailing_zeros();
    for index in 0..size {
        let other = index.reverse_bits() >> shift;
        if index < other {
            wave.swap(index, other);
        }
    }
    let mut width = 2;
    while width <= size {
        let turn = -TAU / width as f64;
        for start in (0..size).step_by(width) {
            for step in 0..width / 2 {
                let (sine, cosine) = (turn * step as f64).sin_cos();
                let [real, imaginary] = wave[start + step + width / 2];
                let turned = [
                    real * cosine - imaginary * sine,
                    real * sine + imaginary * cosine,
                ];
                let own = wave[start + step];
                wave[start + step] = [own[0] + turned[0], own[1] + turned[1]];
                wave[start + step + width / 2] = [own[0] - turned[0], own[1] - turned[1]];
            }
        }
        width *= 2;
    }
}

/// Звук файлом WAV: стерео, числа с плавающей точкой.
pub fn wave_file(sound: &Sound) -> Vec<u8> {
    const FLOATS: u16 = 3;
    let samples = sound.frames.as_flattened();
    let bytes = u32::try_from(samples.len() * 4).unwrap();
    let mut file = Vec::with_capacity(44 + samples.len() * 4);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + bytes).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    for number in [FLOATS, 2] {
        file.extend_from_slice(&number.to_le_bytes());
    }
    file.extend_from_slice(&sound.rate.to_le_bytes());
    file.extend_from_slice(&(sound.rate * 8).to_le_bytes());
    for number in [8u16, 32] {
        file.extend_from_slice(&number.to_le_bytes());
    }
    file.extend_from_slice(b"data");
    file.extend_from_slice(&bytes.to_le_bytes());
    file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    file
}
