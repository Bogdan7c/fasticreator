//! Встроенные узлы на Rust. Действия и их порядок те же, что в `node.wgsl` рядом с описанием: иначе последние
//! знаки разошлись бы.
mod basic;
mod bass;
mod bell;
mod drum;
mod echo;
mod filter;
mod impact;
mod pad;
mod reverb;
mod shaping;
mod tools;
mod wind;

use crate::{
    orders::{Cursor, Orders},
    score::{Hit, Segment, SoundingNote},
    wave::Phase,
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
    Pad,
    Bass,
    Bell,
    Drum,
    Impact,
    Wind,
    Filter,
    Reverb,
    Echo,
    Chorus,
    Saturate,
    Stereo,
    Duck,
}

/// Вход: отсчёты кольца и место, с которого начинается блок.
type Input<'a> = Option<(&'a [f32], Cursor)>;

/// Память узла в одном блоке.
#[derive(Default)]
pub(super) struct Kept<'a> {
    pub(super) samples: &'a mut [f32],
    pub(super) cursor: Cursor,
    pub(super) lanes: usize,
    pub(super) channels: usize,
}

impl Kept<'_> {
    /// Отсчёт кольца рядом с началом блока: меньше нуля — из прошлых блоков.
    fn at(&self, frame: i64, lane: usize, channel: usize) -> f32 {
        self.samples[self.place(frame, lane, channel)]
    }

    fn set(&mut self, frame: i64, lane: usize, channel: usize, value: f32) {
        let place = self.place(frame, lane, channel);
        self.samples[place] = value;
    }

    /// Число номер `cell`: у ячеек места по кругу нет.
    fn cell(&self, cell: usize, channel: usize) -> f32 {
        self.samples[cell * self.channels + channel]
    }

    fn set_cell(&mut self, cell: usize, channel: usize, value: f32) {
        self.samples[cell * self.channels + channel] = value;
    }

    fn place(&self, frame: i64, lane: usize, channel: usize) -> usize {
        (self.cursor.at(frame) * self.lanes + lane) * self.channels + channel
    }
}

/// Памяти у встроенного узла не больше.
pub(super) const MOST_MEMORIES: usize = 2;

/// Всё, что узел видит в одном блоке.
pub(super) struct Work<'a> {
    pub(super) orders: &'a Orders,
    pub(super) channels: usize,
    pub(super) inputs: [Input<'a>; super::MOST_INPUTS],
    pub(super) memories: [Kept<'a>; MOST_MEMORIES],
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

/// Слова, которые несёт один голос.
#[derive(Clone, Copy)]
struct Carried<'a>(&'a [u32]);

impl Carried<'_> {
    fn number(self, place: usize) -> f32 {
        f32::from_bits(self.0[place])
    }

    /// Фаза ручки в герцах: её шаг лежит сразу за самим числом.
    fn phase(self, place: usize, age: u32) -> Phase {
        Phase(self.0[place + 1].wrapping_mul(age))
    }
}

/// Голоса вместе с их словами.
fn voices<'a, T>(list: &'a [T], words: &'a [u32]) -> impl Iterator<Item = (&'a T, Carried<'a>)> {
    let own = words.len().checked_div(list.len()).unwrap_or(0);
    let voices = list.iter().enumerate();
    voices.map(move |(index, voice)| (voice, Carried(&words[index * own..(index + 1) * own])))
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

    /// Пишет левый и правый каналы. Звук одного канала берётся слева, а третьему и дальше достаётся тишина.
    fn put_sides(&mut self, frame: usize, sides: [f32; 2]) {
        let told = &mut self.told[frame * self.channels..(frame + 1) * self.channels];
        let sides = sides.into_iter().chain(std::iter::repeat(0.0));
        for (sample, side) in told.iter_mut().zip(sides) {
            *sample = side;
        }
    }

    fn notes(&self) -> impl Iterator<Item = (&'a SoundingNote, Carried<'a>)> {
        voices(&self.orders.notes, &self.orders.note_words)
    }

    fn hits(&self) -> impl Iterator<Item = (&'a Hit, Carried<'a>)> {
        voices(&self.orders.hits, &self.orders.hit_words)
    }
}

impl KernelKind {
    pub(super) fn run(self, work: &mut Work<'_>) {
        match self {
            Self::Sine => basic::tone(work),
            Self::Impulses => basic::impulses(work),
            Self::Gain => basic::gain(work),
            Self::Delay => basic::delay(work),
            Self::Soften => basic::soften(work),
            Self::Mixer => basic::mixer(work),
            Self::Pad => pad::pad(work),
            Self::Bass => bass::bass(work),
            Self::Bell => bell::bell(work),
            Self::Drum => drum::drum(work),
            Self::Impact => impact::impact(work),
            Self::Wind => wind::wind(work),
            Self::Filter => filter::filter(work),
            Self::Reverb => reverb::reverb(work),
            Self::Echo => echo::echo(work),
            Self::Chorus => shaping::chorus(work),
            Self::Saturate => shaping::saturate(work),
            Self::Stereo => shaping::stereo(work),
            Self::Duck => shaping::duck(work),
        }
    }
}
