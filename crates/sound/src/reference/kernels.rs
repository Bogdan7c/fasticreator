//! Встроенные узлы на Rust. Действия и их порядок те же, что в `node.wgsl` рядом с описанием: иначе последние
//! знаки разошлись бы.
use crate::{
    orders::{Cursor, Orders},
    score::Segment,
    wave::{Phase, sine},
};

/// Какой из встроенных узлов считать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KernelKind {
    Sine,
    Impulses,
    Gain,
    Delay,
    Soften,
    Mixer,
}

/// Вход: отсчёты кольца и место, с которого начинается блок.
type Input<'a> = Option<(&'a [f32], Cursor)>;

/// Всё, что узел видит в одном блоке.
pub(super) struct Work<'a> {
    pub(super) orders: &'a Orders,
    pub(super) channels: usize,
    pub(super) inputs: [Input<'a>; super::MOST_INPUTS],
    /// Память узла. Больше одной у встроенных не бывает.
    pub(super) memory: Option<(&'a mut [f32], Cursor)>,
    pub(super) told: &'a mut [f32],
}

/// Кривая ручки, которую читают по порядку.
struct Curve<'a> {
    segments: &'a [Segment],
    at: usize,
}

impl Curve<'_> {
    fn segment(&mut self, frame: i32) -> &Segment {
        while let Some(next) = self.segments.get(self.at + 1)
            && next.begins <= frame
        {
            self.at += 1;
        }
        &self.segments[self.at]
    }

    fn value(&mut self, frame: i32) -> f32 {
        self.segment(frame).value_at(frame)
    }

    fn phase(&mut self, frame: i32) -> Phase {
        self.segment(frame).phase_at(frame)
    }
}

impl<'a> Work<'a> {
    fn curve(&self, knob: usize) -> Curve<'a> {
        Curve {
            segments: &self.orders.segments[self.orders.knobs[knob].clone()],
            at: 0,
        }
    }

    fn curves<const COUNT: usize>(&self) -> [Curve<'a>; COUNT] {
        std::array::from_fn(|knob| self.curve(knob))
    }

    fn input(&self, port: usize, frame: usize, channel: usize) -> f32 {
        self.input_at(port, frame as i64, channel)
    }

    /// Отсчёт входа рядом с нужным: меньше нуля — из прошлых блоков.
    fn input_at(&self, port: usize, frame: i64, channel: usize) -> f32 {
        self.inputs[port].map_or(0.0, |(samples, cursor)| {
            samples[cursor.at(frame) * self.channels + channel]
        })
    }

    /// Пишет один и тот же отсчёт во все каналы.
    fn put_everywhere(&mut self, frame: usize, value: f32) {
        self.told[frame * self.channels..(frame + 1) * self.channels].fill(value);
    }
}

impl KernelKind {
    pub(super) fn run(self, work: &mut Work<'_>) {
        match self {
            Self::Sine => tone(work),
            Self::Impulses => impulses(work),
            Self::Gain => gain(work),
            Self::Delay => delay(work),
            Self::Soften => soften(work),
            Self::Mixer => mixer(work),
        }
    }
}

fn tone(work: &mut Work<'_>) {
    let [mut frequency, mut level, mut voices, mut spread] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let count = voices.value(at) as u32;
        let (first, apart) = (frequency.phase(at), spread.phase(at));
        let mut sum = 0.0;
        for voice in 0..count {
            let phase = first.0.wrapping_add(apart.0.wrapping_mul(voice));
            sum += sine(Phase(phase));
        }
        work.put_everywhere(frame, sum / count as f32 * level.value(at));
    }
}

fn impulses(work: &mut Work<'_>) {
    let [mut level] = work.curves();
    work.told.fill(0.0);
    for hit in &work.orders.hits {
        let at = usize::try_from(hit.offset).ok();
        if let Some(frame) = at.filter(|frame| *frame < work.orders.frames as usize) {
            let sum = work.told[frame * work.channels] + hit.strength;
            work.put_everywhere(frame, sum);
        }
    }
    for frame in 0..work.orders.frames as usize {
        let sum = work.told[frame * work.channels];
        work.put_everywhere(frame, sum * level.value(frame as i32));
    }
}

fn gain(work: &mut Work<'_>) {
    let [mut level] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let level = level.value(frame as i32);
        for channel in 0..work.channels {
            work.told[frame * work.channels + channel] = work.input(0, frame, channel) * level;
        }
    }
}

fn delay(work: &mut Work<'_>) {
    let [mut time, mut feedback, mut mix] = work.curves();
    let hertz = work.orders.hertz as f32;
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let back = ((time.value(at) * hertz).round_ties_even() as i64).max(1);
        let (feedback, share) = (feedback.value(at), mix.value(at));
        for channel in 0..work.channels {
            let fresh = work.input(0, frame, channel);
            let Some((line, cursor)) = &mut work.memory else {
                return;
            };
            let past = line[cursor.at(frame as i64 - back) * work.channels + channel];
            line[cursor.at(frame as i64) * work.channels + channel] = fresh + past * feedback;
            work.told[frame * work.channels + channel] = fresh * (1.0 - share) + past * share;
        }
    }
}

fn soften(work: &mut Work<'_>) {
    let [mut reach] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let side = reach.value(frame as i32) as i64;
        let whole = (side + 1) as f32;
        for channel in 0..work.channels {
            let mut sum = 0.0;
            for step in -side..=side {
                let weight = (whole - step.abs() as f32) / (whole * whole);
                sum += work.input_at(0, frame as i64 + step, channel) * weight;
            }
            work.told[frame * work.channels + channel] = sum;
        }
    }
}

fn mixer(work: &mut Work<'_>) {
    let mut levels: [Curve<'_>; 4] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let levels = levels.each_mut().map(|level| level.value(frame as i32));
        for channel in 0..work.channels {
            let mut sum = 0.0;
            for (port, level) in levels.iter().enumerate() {
                sum += work.input(port, frame, channel) * level;
            }
            work.told[frame * work.channels + channel] = sum;
        }
    }
}
