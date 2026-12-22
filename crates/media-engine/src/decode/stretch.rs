//! Звук со скоростью, которая меняется по ходу клипа, или с высотой, которая идёт за скоростью.
//!
//! Место каждого отсчёта берётся из хода самого клипа, а не копится из темпа. Поэтому звук не
//! уплывает от картинки, сколько бы разгонов ни было позади, и начать можно с любого места.
//!
//! Высоту держит сложение окон (WSOLA): звук режется на окна по сорок миллисекунд, и каждое
//! следующее берётся там, где оно лучше всего продолжает предыдущее. Окно может отойти от
//! своего места не дальше [`SEARCH`]: такого расхождения с картинкой не заметить.
use super::audio::AudioReader;
use crate::{
    error::Result,
    time::{MediaTime, TICKS_PER_SECOND},
    timeline::{MediaSegment, Pitch},
};
use std::{f64::consts::PI, ops::Range, sync::LazyLock};

/// Половина окна и дальность поиска, в долях секунды.
const HOP: u32 = 50;
const SEARCH: u32 = 100;
/// Первый, грубый поиск смотрит каждое четвёртое место по каждому четвёртому отсчёту.
const COARSE: usize = 4;
/// Сколько материала читать за раз, в отсчётах.
const CHUNK: usize = 2048;

/// Запас позади ядра: на разгоне оно растёт и тянется к отсчётам, которые уже прошли.
const KERNEL_BEHIND: i64 = 512;
/// Полуширина ядра, которым считается звук между отсчётами.
const KERNEL_REACH: usize = 12;
const KERNEL_STEPS: usize = 512;
/// Больше редактор и не даёт поставить; дальше срез уже не слышен.
const KERNEL_WIDEST: f64 = 32.0;

/// Половина ядра: синус, приглушённый к краям. Значения между записями — по прямой.
static KERNEL: LazyLock<Vec<f32>> = LazyLock::new(|| {
    (0..=KERNEL_REACH * KERNEL_STEPS + 1)
        .map(|index| {
            let at = index as f64 / KERNEL_STEPS as f64;
            let share = at / KERNEL_REACH as f64;
            if index == 0 {
                1.0
            } else if share >= 1.0 {
                0.0
            } else {
                let window = 0.42 + 0.5 * (PI * share).cos() + 0.08 * (2.0 * PI * share).cos();
                ((PI * at).sin() / (PI * at) * window) as f32
            }
        })
        .collect()
});

/// Материал в том порядке, в котором его проходит клип, на обычной скорости.
struct Travel {
    /// Читатель на скорости ±1: обратный ход разворачивает он сам.
    plain: AudioReader,
    channels: usize,
    /// Прочитанное, которое ещё может понадобиться.
    heard: Vec<f32>,
    /// Номер первого отсчёта в `heard`; номера идут от точки старта.
    first: i64,
}

impl Travel {
    fn start_at(&mut self, at: MediaTime) -> Result<()> {
        self.plain.seek(at)?;
        self.heard.clear();
        self.first = 0;
        Ok(())
    }

    /// Готовит отсчёты `wanted`; более ранние забывает.
    fn hold(&mut self, wanted: Range<i64>) -> Result<()> {
        let extra = (wanted.start - self.first).max(0) as usize * self.channels;
        // Выбрасываем крупными кусками, чтобы не сдвигать память на каждый вызов.
        if extra > self.heard.len() / 2 {
            let gone = extra.min(self.heard.len());
            self.heard.drain(..gone);
            self.first += (gone / self.channels) as i64;
        }
        while self.end() < wanted.end {
            let ready = self.heard.len();
            self.heard.resize(ready + CHUNK * self.channels, 0.0);
            self.plain.read(&mut self.heard[ready..])?;
            // На быстром участке часть материала не нужна уже сейчас.
            if self.end() <= wanted.start {
                self.first = self.end();
                self.heard.clear();
            }
        }
        Ok(())
    }

    fn end(&self) -> i64 {
        self.first + (self.heard.len() / self.channels) as i64
    }

    /// До точки старта — тишина.
    fn sample(&self, at: i64, channel: usize) -> f32 {
        let place = at - self.first;
        if place < 0 {
            return 0.0;
        }
        let index = place as usize * self.channels + channel;
        self.heard.get(index).copied().unwrap_or(0.0)
    }

    /// Все каналы вместе: искать похожее место хватает и так.
    fn loudness(&self, at: i64) -> f32 {
        (0..self.channels)
            .map(|channel| self.sample(at, channel))
            .sum()
    }
}

pub(crate) struct StretchedSound {
    travel: Travel,
    /// Момент материала, от которого считаются номера отсчётов.
    base: f64,
    /// Готовое, но ещё не отданное окно.
    ready: Vec<f32>,
    consumed: usize,
    /// Номер следующего окна от начала клипа.
    next_window: i64,
    /// Где в материале естественно продолжается последнее окно.
    continuation: i64,
}

impl StretchedSound {
    /// `plain` читает тот же материал в ту же сторону на обычной скорости.
    pub(crate) fn new(plain: AudioReader) -> Self {
        let channels = usize::from(plain.shape().format.channels.max(1));
        Self {
            travel: Travel {
                plain,
                channels,
                heard: Vec::new(),
                first: 0,
            },
            base: 0.0,
            ready: Vec::new(),
            consumed: 0,
            next_window: 0,
            continuation: 0,
        }
    }

    fn rate(&self) -> u32 {
        self.travel.plain.shape().format.sample_rate
    }

    fn hop(&self) -> usize {
        (self.rate() / HOP).max(1) as usize
    }

    fn search(&self) -> i64 {
        i64::from(self.rate() / SEARCH)
    }

    /// Где в материале звучит отсчёт клипа `at`, в отсчётах от точки старта.
    fn place(&self, segment: &MediaSegment, at: f64) -> f64 {
        let rate = f64::from(self.rate());
        let ticks = segment.source_ticks(at * TICKS_PER_SECOND as f64 / rate);
        let travelled = if segment.pace.is_backward() {
            self.base - ticks
        } else {
            ticks - self.base
        };
        travelled * rate / TICKS_PER_SECOND as f64
    }

    /// Ставит чтение на отсчёт клипа `at`.
    pub(crate) fn seek(&mut self, segment: &MediaSegment, at: i64) -> Result<()> {
        let window = at.div_euclid(self.hop() as i64);
        let rate = self.rate();
        let start = MediaTime::from_samples(window * self.hop() as i64, rate);
        // Окну и ядру нужен материал и до своего места.
        let lead = MediaTime::from_samples(self.hop() as i64 * 2 + self.search(), rate);
        let source = segment.source_time(start);
        let base = if segment.pace.is_backward() {
            source.saturating_add(lead)
        } else {
            source.saturating_sub(lead).max(MediaTime::ZERO)
        };
        self.travel.start_at(base)?;
        self.base = base.ticks() as f64;
        self.next_window = window;
        self.continuation = self
            .place(segment, (window * self.hop() as i64) as f64)
            .round() as i64;
        self.ready.clear();
        self.produce(segment)?;
        self.consumed = (at - window * self.hop() as i64) as usize * self.travel.channels;
        Ok(())
    }

    /// Заполняет `target` следующими отсчётами; где материала нет — тишина.
    pub(crate) fn read(&mut self, segment: &MediaSegment, target: &mut [f32]) -> Result<()> {
        let mut filled = 0;
        while filled < target.len() {
            if self.consumed == self.ready.len() {
                self.produce(segment)?;
                self.consumed = 0;
            }
            let count = (self.ready.len() - self.consumed).min(target.len() - filled);
            target[filled..filled + count]
                .copy_from_slice(&self.ready[self.consumed..self.consumed + count]);
            filled += count;
            self.consumed += count;
        }
        Ok(())
    }

    /// Следующее окно длиной [`Self::hop`].
    fn produce(&mut self, segment: &MediaSegment) -> Result<()> {
        let start = self.next_window * self.hop() as i64;
        self.next_window += 1;
        self.ready.clear();
        match segment.pitch {
            Pitch::Keep => self.overlap(segment, start),
            Pitch::FollowSpeed => self.resample(segment, start),
        }
    }

    /// Окно, в котором предыдущий кусок затихает, а следующий нарастает.
    fn overlap(&mut self, segment: &MediaSegment, start: i64) -> Result<()> {
        let hop = self.hop() as i64;
        // Громче всего новый кусок звучит в конце этого окна: там он и обязан стоять на месте.
        let wanted = self.place(segment, (start + hop) as f64).round() as i64 - hop;
        let search = self.search();
        let earliest = self.continuation.min(wanted - search);
        let latest = self.continuation.max(wanted + search) + hop;
        self.travel.hold(earliest..latest)?;
        let chosen = self.best_place(wanted);
        for index in 0..hop {
            let share = (index as f64 + 0.5) / hop as f64;
            let rise = (0.5 - 0.5 * (PI * share).cos()) as f32;
            for channel in 0..self.travel.channels {
                let before = self.travel.sample(self.continuation + index, channel);
                let after = self.travel.sample(chosen + index, channel);
                self.ready.push(before + (after - before) * rise);
            }
        }
        self.continuation = chosen + hop;
        Ok(())
    }

    /// Место рядом с `wanted`, где материал больше всего похож на продолжение прежнего куска.
    fn best_place(&self, wanted: i64) -> i64 {
        let search = self.search();
        // Само продолжение похоже на себя лучше всего: пока оно рядом, звук идёт без склеек.
        if (self.continuation - wanted).abs() <= search {
            return self.continuation;
        }
        let hop = self.hop() as i64;
        let from = wanted - search;
        let read = |start: i64, count: i64| -> Vec<f32> {
            (start..start + count)
                .map(|at| self.travel.loudness(at))
                .collect()
        };
        let pattern = read(self.continuation, hop);
        let around = read(from, search * 2 + hop);
        let likeness = |offset: usize, step: usize| {
            let (mut product, mut energy) = (0.0_f32, 1e-9_f32);
            for index in (0..pattern.len()).step_by(step) {
                let sample = around[offset + index];
                product += pattern[index] * sample;
                energy += sample * sample;
            }
            product / energy.sqrt()
        };
        let best = |offsets: &mut dyn Iterator<Item = usize>, step: usize| {
            offsets
                .map(|offset| (offset, likeness(offset, step)))
                .fold((search as usize, f32::MIN), |best, next| {
                    if next.1 > best.1 { next } else { best }
                })
                .0
        };
        let last = search as usize * 2;
        let rough = best(&mut (0..=last).step_by(COARSE), COARSE);
        let near = rough.saturating_sub(COARSE)..=(rough + COARSE).min(last);
        from + best(&mut near.into_iter(), 1) as i64
    }

    /// Окно, где материал проигран быстрее или медленнее вместе с высотой.
    fn resample(&mut self, segment: &MediaSegment, start: i64) -> Result<()> {
        let hop = self.hop();
        let places: Vec<f64> = (0..=hop as i64)
            .map(|index| self.place(segment, (start + index) as f64))
            .collect();
        for pair in places.windows(2) {
            // На ускорении всё выше половины новой частоты срезается, иначе оно загудит внизу.
            // Предел держит память: постоянная скорость из файла бывает любой.
            let stretch = (pair[1] - pair[0]).clamp(1.0, KERNEL_WIDEST);
            let reach = (KERNEL_REACH as f64 * stretch).ceil() as i64;
            let nearest = pair[0].floor() as i64;
            let taps = nearest - reach + 1..nearest + reach + 1;
            self.travel.hold(taps.start - KERNEL_BEHIND..taps.end)?;
            let weights: Vec<f32> = taps
                .clone()
                .map(|at| kernel((at as f64 - pair[0]).abs() / stretch))
                .collect();
            let total: f32 = weights.iter().sum();
            for channel in 0..self.travel.channels {
                let sum: f32 = taps
                    .clone()
                    .zip(&weights)
                    .map(|(at, weight)| self.travel.sample(at, channel) * weight)
                    .sum();
                self.ready.push(sum / total);
            }
        }
        Ok(())
    }
}

fn kernel(distance: f64) -> f32 {
    let place = distance * KERNEL_STEPS as f64;
    let index = place as usize;
    match KERNEL.get(index..index + 2) {
        Some(pair) => pair[0] + (pair[1] - pair[0]) * place.fract() as f32,
        None => 0.0,
    }
}
