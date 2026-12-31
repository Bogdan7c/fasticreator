//! Из каких частот состоит звук файла: сила двадцати четырёх полос сто раз в секунду.
//!
//! Полосы узкие и стоят ровно по слуху, поэтому «бас» — не отдельный замер, а сумма нужных полос:
//! его границы меняют, не слушая файл заново.
use super::{HEARING, LISTENING_BLOCK, time_of};
use crate::{
    decode::audio::{AudioReader, AudioShape},
    error::{EngineError, Result},
    time::MediaTime,
    timeline::{AudioFormat, PlaybackSpeed},
};
use std::{ops::Range, path::Path};

/// Полос столько, чтобы соседние расходились примерно на треть октавы.
const BANDS: usize = 24;
/// Ниже — уже не звук, а дрожь динамика; выше у музыки почти ничего нет.
const LOWEST: f32 = 30.0;
const HIGHEST: f32 = 16_000.0;
/// Острота одного фильтра. Их два подряд: вместе склон достаточно крут, чтобы голос не читался как
/// бас, а удар барабана не размазывался.
const SHARPNESS: f32 = 2.6;

/// Сила хранится в половинах децибела от этой тишины: одного байта хватает с запасом.
const SILENCE_DB: f32 = -100.0;
const STEPS_PER_DB: f32 = 2.0;

/// Прослушанный файл.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SoundBands {
    steps: Vec<[u8; BANDS]>,
}

impl SoundBands {
    /// Сколько замеров приходится на секунду. От этого зависит точность, а не вкус: кадр и у
    /// самого быстрого монтажа длиннее.
    pub const STEPS_PER_SECOND: u32 = 100;

    /// Мощность звука между частотами `low` и `high` в каждом замере, от начала файла.
    ///
    /// Полоса, которую граница режет посередине, считается своей долей.
    pub fn power_between(&self, low: f32, high: f32) -> Vec<f32> {
        let shares: [f32; BANDS] = std::array::from_fn(|band| {
            let (from, to) = edges(band);
            let (low, high) = (low.max(1.0).ln(), high.max(1.0).ln());
            let (from, to) = (from.ln(), to.ln());
            ((high.min(to) - low.max(from)) / (to - from)).clamp(0.0, 1.0)
        });
        let known: [f32; 256] = std::array::from_fn(|step| power_of(step as u8));
        self.steps
            .iter()
            .map(|bands| {
                let parts = bands.iter().zip(shares);
                parts
                    .map(|(step, share)| known[usize::from(*step)] * share)
                    .sum()
            })
            .collect()
    }
}

/// Полоса частот и средняя мощность звука в ней.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub from_hertz: f32,
    pub to_hertz: f32,
    pub power: f32,
}

impl SoundBands {
    /// Каждая полоса в среднем за эти секунды, от низких к высоким.
    pub fn averages(&self, seconds: Range<f64>) -> Vec<Band> {
        let place = |at: f64| {
            let step = (at * f64::from(Self::STEPS_PER_SECOND)).round().max(0.0) as usize;
            step.min(self.steps.len())
        };
        let (from, to) = (place(seconds.start), place(seconds.end));
        let steps = &self.steps[from.min(to)..to];
        (0..BANDS)
            .map(|band| {
                let sum: f32 = steps.iter().map(|step| power_of(step[band])).sum();
                let (from_hertz, to_hertz) = edges(band);
                Band {
                    from_hertz,
                    to_hertz,
                    power: sum / steps.len().max(1) as f32,
                }
            })
            .collect()
    }
}

/// Границы полосы в герцах. Шаг по высоте звука одинаковый: так устроен слух.
fn edges(band: usize) -> (f32, f32) {
    let at = |step: usize| LOWEST * (HIGHEST / LOWEST).powf(step as f32 / BANDS as f32);
    (at(band), at(band + 1))
}

fn power_of(step: u8) -> f32 {
    if step == 0 {
        return 0.0;
    }
    10f32.powf((SILENCE_DB + f32::from(step) / STEPS_PER_DB) / 10.0)
}

fn step_of(power: f32) -> u8 {
    let decibels = 10.0 * power.max(f32::MIN_POSITIVE).log10();
    // Приведение само прижимает число к краям байта.
    ((decibels - SILENCE_DB) * STEPS_PER_DB).round() as u8
}

/// Слушает файл от начала до конца и раскладывает его по полосам. Что говорят `should_stop`, сказано у [`listen`](super::listen).
pub fn hear_bands(path: &Path, should_stop: impl Fn(MediaTime) -> bool) -> Result<SoundBands> {
    let shape = AudioShape {
        format: HEARING,
        speed: PlaybackSpeed::NORMAL,
    };
    let mut reader = AudioReader::open(path, shape)?;
    let mut meter = BandMeter::new(HEARING);
    let mut block = vec![0.0; LISTENING_BLOCK];
    let mut heard = 0;
    loop {
        if should_stop(time_of(heard)) {
            return Err(EngineError::Cancelled);
        }
        let read = reader.read(&mut block)?;
        heard += read;
        for frame in block[..read].chunks_exact(usize::from(HEARING.channels)) {
            meter.push(frame);
        }
        if read < block.len() {
            break;
        }
    }
    Ok(meter.finish())
}

type Lanes = [f32; BANDS];

/// Один полосовой фильтр на каждую полосу. Числа лежат рядами, поэтому процессор считает полосы
/// пачками. Форма с двумя накопителями выбрана за точность: обычной не хватает разрядов на
/// тридцати герцах.
struct Filters {
    /// Ширина полосы пропускания и три множителя, выведенные из частоты.
    width: f32,
    first: Lanes,
    second: Lanes,
    third: Lanes,
}

#[derive(Clone, Copy)]
struct Memory {
    fast: Lanes,
    slow: Lanes,
}

impl Memory {
    const EMPTY: Self = Self {
        fast: [0.0; BANDS],
        slow: [0.0; BANDS],
    };
}

impl Filters {
    fn new(rate: f32) -> Self {
        let width = 1.0 / SHARPNESS;
        let turn = |band| (std::f32::consts::PI * center(band) / rate).tan();
        let first = std::array::from_fn(|band| 1.0 / (1.0 + turn(band) * (turn(band) + width)));
        let second = std::array::from_fn(|band| turn(band) * first[band]);
        Self {
            width,
            first,
            second,
            third: std::array::from_fn(|band| turn(band) * second[band]),
        }
    }

    /// Пропускает по одному отсчёту через каждую полосу.
    #[expect(
        clippy::needless_range_loop,
        reason = "шесть массивов идут в ногу: одним номером полосы это видно, цепочкой zip — нет"
    )]
    fn run(&self, memory: &mut Memory, sound: &mut Lanes) {
        for band in 0..BANDS {
            let (fast, slow) = (memory.fast[band], memory.slow[band]);
            let rest = sound[band] - slow;
            let middle = self.first[band] * fast + self.second[band] * rest;
            let low = slow + self.second[band] * fast + self.third[band] * rest;
            memory.fast[band] = 2.0 * middle - fast;
            memory.slow[band] = 2.0 * low - slow;
            sound[band] = self.width * middle;
        }
    }
}

fn center(band: usize) -> f32 {
    let (low, high) = edges(band);
    (low * high).sqrt()
}

pub(super) struct BandMeter {
    filters: Filters,
    /// Два фильтра подряд помнят каждый своё.
    memory: [Memory; 2],
    sums: Lanes,
    counted: usize,
    /// Отсчётов в одном замере.
    length: usize,
    steps: Vec<[u8; BANDS]>,
}

impl BandMeter {
    pub(super) fn new(format: AudioFormat) -> Self {
        Self {
            filters: Filters::new(format.sample_rate as f32),
            memory: [Memory::EMPTY; 2],
            sums: [0.0; BANDS],
            counted: 0,
            length: (format.sample_rate / SoundBands::STEPS_PER_SECOND).max(1) as usize,
            steps: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, frame: &[f32]) {
        let together = frame.iter().sum::<f32>() / frame.len() as f32;
        let mut sound = [together; BANDS];
        for memory in &mut self.memory {
            self.filters.run(memory, &mut sound);
        }
        for (sum, sample) in self.sums.iter_mut().zip(sound) {
            *sum += sample * sample;
        }
        self.counted += 1;
        if self.counted == self.length {
            self.close();
        }
    }

    fn close(&mut self) {
        let share = 1.0 / self.counted as f32;
        self.steps.push(self.sums.map(|sum| step_of(sum * share)));
        self.sums = [0.0; BANDS];
        self.counted = 0;
    }

    /// Узкий фильтр отвечает с опозданием, и тем большим, чем ниже звук: у баса это целый кадр.
    /// Поэтому замеры каждой полосы сдвигаются обратно, на свой удар.
    pub(super) fn finish(mut self) -> SoundBands {
        let late: [usize; BANDS] = std::array::from_fn(|band| {
            let seconds = 2.0 * SHARPNESS / (std::f32::consts::PI * center(band));
            (seconds * SoundBands::STEPS_PER_SECOND as f32).round() as usize
        });
        let longest = late.into_iter().max().unwrap_or_default();
        // Досчитываем то, что фильтры ещё не договорили.
        let length = self.steps.len() + usize::from(self.counted > 0);
        while self.counted > 0 || self.steps.len() < length + longest {
            self.push(&[0.0]);
        }
        let steps = (0..length)
            .map(|step| std::array::from_fn(|band| self.steps[step + late[band]][band]))
            .collect();
        SoundBands { steps }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::media;

    fn heard(name: &str, source: &str) -> SoundBands {
        let path = media(name, &format!("-f lavfi -i {source}"));
        hear_bands(&path, |_| false).unwrap()
    }

    fn mean(power: &[f32]) -> f32 {
        power.iter().sum::<f32>() / power.len() as f32
    }

    /// Каждый звук виден у себя, и в чужих полосах его в сто раз меньше.
    #[test]
    fn low_and_high_sounds_do_not_mix() {
        for (name, frequency, own, foreign) in [
            ("bass.wav", 60, (30.0, 150.0), (400.0, 16_000.0)),
            ("voice.wav", 900, (400.0, 2_500.0), (30.0, 150.0)),
            ("cymbal.wav", 7_000, (3_000.0, 16_000.0), (30.0, 1_500.0)),
        ] {
            let bands = heard(
                name,
                &format!("aevalsrc=0.5*sin(2*PI*{frequency}*t):s=48000:d=1"),
            );
            let settled = |(low, high)| mean(&bands.power_between(low, high)[30..90]);
            assert!(settled(own) > 100.0 * settled(foreign), "{name}");
            // Полосы перекрываются, но общая мощность остаётся того же порядка.
            assert!((0.02..0.25).contains(&settled(own)), "{}", settled(own));
        }
    }

    /// Удар баса стоит там, где он звучит, а не там, где его дослушал фильтр.
    #[test]
    fn a_drum_is_heard_when_it_strikes() {
        let bands = heard(
            "drum.wav",
            "aevalsrc=if(between(t\\,0.5\\,0.65)\\,0.8*sin(2*PI*55*t)\\,0):s=48000:d=1.5",
        );
        assert_eq!(bands.steps.len(), 150);
        let power = bands.power_between(30.0, 150.0);
        let highest = power.iter().copied().fold(0.0, f32::max);
        let first = power.iter().position(|it| *it > highest * 0.25).unwrap();
        assert!((48..=54).contains(&first), "услышан на шаге {first}");
        assert!(power[20] < highest * 1e-4, "до удара тихо");
        assert!(power[100] < highest * 1e-3, "и после него тоже");
    }

    #[test]
    fn listening_can_be_cancelled() {
        let path = media("cancelled.wav", "-f lavfi -i sine=duration=1");
        let stopped = hear_bands(&path, |_| true);
        assert_eq!(stopped, Err(EngineError::Cancelled));
    }

    #[test]
    fn a_split_band_counts_by_its_share() {
        let whole = SoundBands {
            steps: vec![[180; BANDS]],
        };
        let all = whole.power_between(20.0, 20_000.0)[0];
        let halves = whole.power_between(20.0, 700.0)[0] + whole.power_between(700.0, 20_000.0)[0];
        assert!((all / halves - 1.0).abs() < 1e-3);
        assert_eq!(whole.power_between(500.0, 100.0), [0.0], "пустой отрезок");
    }

    /// Не проверка, а замер: сколько занимает час звука. Запускается руками.
    #[test]
    #[ignore = "замер скорости"]
    fn measure_listening_speed() {
        let path = media("long.wav", "-f lavfi -i anoisesrc=d=600:c=pink:r=48000");
        let started = std::time::Instant::now();
        let bands = hear_bands(&path, |_| false).unwrap();
        let spent = started.elapsed().as_secs_f64();
        eprintln!(
            "10 минут звука: {spent:.2} с, {} замеров",
            bands.steps.len()
        );
    }
}
