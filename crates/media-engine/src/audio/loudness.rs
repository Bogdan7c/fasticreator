//! Громкость, какой её слышит человек, в LUFS: ITU-R BS.1770-5 и EBU R128.
//!
//! Пик волны о громкости почти ничего не говорит. Здесь звук сначала проходит через фильтр,
//! похожий на слух, потом усредняется кусками по 400 мс, а паузы в общий счёт не идут.
use crate::timeline::AudioFormat;
use std::collections::VecDeque;

/// Кусок счёта начинается каждые 100 мс, а длится четыре таких шага.
const STEPS_PER_SECOND: u32 = 10;
const MOMENTARY_STEPS: usize = 4;
/// Окно громкости «за последние три секунды».
const SHORT_TERM_STEPS: usize = 30;
/// Тише этого — тишина.
const ABSOLUTE_GATE: f64 = -70.0;
/// Куски слабее средней мощности во столько раз — паузы: это 10 единиц громкости.
const RELATIVE_GATE: f64 = 0.1;

/// Поправка стандарта: с ней синус 997 Гц читается по своему пику.
const OFFSET: f64 = -0.691;

/// Фильтр второго порядка.
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
}

#[derive(Clone, Copy, Default)]
struct BiquadState([f64; 2]);

impl Biquad {
    /// Подъём верхних частот: так голова человека усиливает звук перед ушами.
    fn head(rate: f64) -> Self {
        let turn = (std::f64::consts::PI * 1_681.974_450_955_533 / rate).tan();
        let quality = 0.707_175_236_955_419_6;
        let high = 10f64.powf(3.999_843_853_973_347 / 20.0);
        let band = high.powf(0.499_666_774_154_541_6);
        let scale = 1.0 + turn / quality + turn * turn;
        Self {
            b: [
                (high + band * turn / quality + turn * turn) / scale,
                2.0 * (turn * turn - high) / scale,
                (high - band * turn / quality + turn * turn) / scale,
            ],
            a: [
                2.0 * (turn * turn - 1.0) / scale,
                (1.0 - turn / quality + turn * turn) / scale,
            ],
        }
    }

    /// Срез низов, к которым слух малочувствителен.
    fn lows(rate: f64) -> Self {
        let turn = (std::f64::consts::PI * 38.135_470_876_024_44 / rate).tan();
        let quality = 0.500_327_037_323_877_3;
        let scale = 1.0 + turn / quality + turn * turn;
        Self {
            b: [1.0, -2.0, 1.0],
            a: [
                2.0 * (turn * turn - 1.0) / scale,
                (1.0 - turn / quality + turn * turn) / scale,
            ],
        }
    }

    fn run(&self, state: &mut BiquadState, input: f64) -> f64 {
        let output = self.b[0] * input + state.0[0];
        state.0[0] = self.b[1] * input - self.a[0] * output + state.0[1];
        state.0[1] = self.b[2] * input - self.a[1] * output;
        output
    }
}

/// Звук так, как его слышит человек, и его мощность.
pub(crate) struct KWeighting {
    head: Biquad,
    lows: Biquad,
    /// Состояние фильтров каждого канала.
    states: Vec<[BiquadState; 2]>,
}

impl KWeighting {
    pub(crate) fn new(format: AudioFormat) -> Self {
        let rate = f64::from(format.sample_rate);
        Self {
            head: Biquad::head(rate),
            lows: Biquad::lows(rate),
            states: vec![<[BiquadState; 2]>::default(); usize::from(format.channels.max(1))],
        }
    }

    /// Сумма квадратов услышанного во всех каналах одного отсчёта.
    pub(crate) fn heard_power(&mut self, frame: &[f32]) -> f64 {
        let mut power = 0.0;
        for (sample, [head, lows]) in frame.iter().zip(&mut self.states) {
            let heard = self.head.run(head, f64::from(*sample));
            let heard = self.lows.run(lows, heard);
            power += heard * heard;
        }
        power
    }

    /// Средняя мощность в LUFS.
    pub(crate) fn loudness(power: f64) -> f64 {
        OFFSET + 10.0 * power.max(f64::MIN_POSITIVE).log10()
    }

    /// Мощность, у которой такая громкость.
    pub(crate) fn power(loudness: f64) -> f64 {
        10f64.powf((loudness - OFFSET) / 10.0)
    }
}

/// Измеритель громкости: звук подают подряд, кусками любой длины.
pub struct LoudnessMeter {
    channels: usize,
    hearing: KWeighting,
    /// Отсчётов в одном шаге, сколько уже набрано и их сумма квадратов.
    step_length: usize,
    step_filled: usize,
    step_sum: f64,
    /// Средняя мощность последних шагов, новые в конце.
    steps: VecDeque<f64>,
    /// Мощность всех кусков по 400 мс, что громче тишины.
    blocks: Vec<f64>,
}

impl LoudnessMeter {
    pub fn new(format: AudioFormat) -> Self {
        Self {
            channels: usize::from(format.channels.max(1)),
            hearing: KWeighting::new(format),
            step_length: (format.sample_rate / STEPS_PER_SECOND).max(1) as usize,
            step_filled: 0,
            step_sum: 0.0,
            steps: VecDeque::with_capacity(SHORT_TERM_STEPS + 1),
            blocks: Vec::new(),
        }
    }

    /// Отсчёты всех каналов вперемежку.
    pub fn push(&mut self, samples: &[f32]) {
        for frame in samples.chunks_exact(self.channels) {
            self.step_sum += self.hearing.heard_power(frame);
            self.step_filled += 1;
            if self.step_filled == self.step_length {
                self.finish_step();
            }
        }
    }

    fn finish_step(&mut self) {
        self.steps
            .push_back(self.step_sum / self.step_length as f64);
        self.step_sum = 0.0;
        self.step_filled = 0;
        if self.steps.len() > SHORT_TERM_STEPS {
            self.steps.pop_front();
        }
        if let Some(power) = self.latest(MOMENTARY_STEPS)
            && KWeighting::loudness(power) > ABSOLUTE_GATE
        {
            self.blocks.push(power);
        }
    }

    /// Средняя мощность последних `count` шагов, когда столько уже набралось.
    fn latest(&self, count: usize) -> Option<f64> {
        let from = self.steps.len().checked_sub(count)?;
        Some(self.steps.range(from..).sum::<f64>() / count as f64)
    }

    /// Громкость последних трёх секунд. `None` — звука ещё мало или его нет.
    pub fn short_term(&self) -> Option<f64> {
        let heard = self.latest(SHORT_TERM_STEPS).map(KWeighting::loudness)?;
        (heard > ABSOLUTE_GATE).then_some(heard)
    }

    /// Громкость всего поданного без пауз. `None` — ничего слышного не было.
    pub fn integrated(&self) -> Option<f64> {
        gated(&self.blocks)
    }
}

/// Средняя громкость кусков, среди которых пауз уже нет.
fn gated(blocks: &[f64]) -> Option<f64> {
    let mean = |blocks: &mut dyn Iterator<Item = f64>| {
        let (sum, count) = blocks.fold((0.0, 0usize), |(sum, count), power| {
            (sum + power, count + 1)
        });
        (count > 0).then(|| sum / count as f64)
    };
    let gate = mean(&mut blocks.iter().copied())? * RELATIVE_GATE;
    let speaking = blocks.iter().copied().filter(|power| *power > gate);
    mean(&mut { speaking }).map(KWeighting::loudness)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEREO: AudioFormat = AudioFormat {
        sample_rate: 48_000,
        channels: 2,
    };

    /// Синус 997 Гц в обоих каналах с пиком `peak_db`.
    fn tone(peak_db: f64, seconds: f64, format: AudioFormat) -> Vec<f32> {
        let rate = f64::from(format.sample_rate);
        let peak = 10f64.powf(peak_db / 20.0);
        (0..(seconds * rate) as usize)
            .flat_map(|index| {
                let turn = std::f64::consts::TAU * 997.0 * index as f64 / rate;
                std::iter::repeat_n((turn.sin() * peak) as f32, usize::from(format.channels))
            })
            .collect()
    }

    fn close(actual: Option<f64>, expected: f64) {
        let actual = actual.expect("звук слышен");
        assert!(
            (actual - expected).abs() < 0.1,
            "{actual} вместо {expected}"
        );
    }

    /// Опорные случаи EBU Tech 3341: стереосинус −23 dBFS — это −23 LUFS, паузы не в счёт.
    #[test]
    fn reference_signals_read_as_the_standard_says() {
        for sample_rate in [44_100, 48_000, 96_000] {
            let format = AudioFormat {
                sample_rate,
                ..STEREO
            };
            let mut meter = LoudnessMeter::new(format);
            meter.push(&tone(-23.0, 5.0, format));
            close(meter.integrated(), -23.0);
            close(meter.short_term(), -23.0);
        }
        // Случай 3: тихо, громко, тихо — в счёт идёт только громкое.
        let mut meter = LoudnessMeter::new(STEREO);
        for (level, seconds) in [(-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0)] {
            meter.push(&tone(level, seconds, STEREO));
        }
        close(meter.integrated(), -23.0);
    }

    #[test]
    fn silence_has_no_loudness_and_portions_do_not_matter() {
        let mut meter = LoudnessMeter::new(STEREO);
        meter.push(&vec![0.0; 48_000 * 8]);
        assert_eq!((meter.integrated(), meter.short_term()), (None, None));

        let sound = tone(-20.0, 2.0, STEREO);
        let mut whole = LoudnessMeter::new(STEREO);
        whole.push(&sound);
        let mut parts = LoudnessMeter::new(STEREO);
        sound.chunks(2 * 333).for_each(|part| parts.push(part));
        assert_eq!(whole.integrated(), parts.integrated());
    }
}
