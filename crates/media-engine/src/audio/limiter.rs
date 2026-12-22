//! Лимитер: не пускает звук выше потолка и при этом не хрипит.
//!
//! Он видит звук на несколько миллисекунд вперёд и убавляет громкость заранее, плавно, а не
//! срезает верхушку волны. Пока звук ниже потолка, множитель ровно единица.
use std::collections::VecDeque;

/// На сколько вперёд смотреть.
const LOOKAHEAD_SECONDS: f64 = 0.005;
/// За сколько громкость возвращается после громкого места (постоянная времени).
const RELEASE_SECONDS: f64 = 0.1;
/// Убавление хранится целым числом: скользящая сумма целых не копит погрешность, и после
/// громкого места множитель возвращается точно к единице.
const FULL: u32 = 1 << 30;

pub(super) struct Limiter {
    /// Отсчётов впереди.
    lookahead: usize,
    /// Во сколько раз убавление спадает за отсчёт.
    release: f64,
    /// Номер отсчёта, который придёт следующим.
    next: usize,
    /// Самые большие убавления впереди, по убыванию: первое действует на всё окно.
    window: VecDeque<(usize, u32)>,
    /// Последние убавления: их среднее и делает переход плавным.
    history: VecDeque<u32>,
    sum: u64,
}

impl Limiter {
    pub(super) fn new(sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate);
        Self {
            lookahead: Self::lookahead(sample_rate),
            release: (-1.0 / (RELEASE_SECONDS * rate)).exp(),
            next: 0,
            window: VecDeque::new(),
            history: VecDeque::new(),
            sum: 0,
        }
    }

    pub(super) fn lookahead(sample_rate: u32) -> usize {
        (LOOKAHEAD_SECONDS * f64::from(sample_rate)) as usize
    }

    /// Принимает пик следующего отсчёта. Отвечает множителем для отсчёта, который был на
    /// [`Self::lookahead`] раньше; пока столько не набралось, отвечать нечем.
    pub(super) fn push(&mut self, peak: f32, ceiling: f32) -> Option<f32> {
        let index = self.next;
        self.next += 1;
        let needed = reduction(peak, ceiling);
        while self.window.back().is_some_and(|(_, held)| *held <= needed) {
            self.window.pop_back();
        }
        self.window.push_back((index, needed));
        let ready = index.checked_sub(self.lookahead)?;
        while self.window.front().is_some_and(|(at, _)| *at < ready) {
            self.window.pop_front();
        }
        let ahead = self.window.front().map_or(0, |(_, held)| *held);
        // Отпускание: громкость возвращается постепенно, но никогда не раньше, чем можно.
        let released = self
            .history
            .back()
            .map_or(0, |held| (f64::from(*held) * self.release) as u32);
        let held = ahead.max(released);
        let span = self.lookahead + 1;
        if self.history.is_empty() {
            // Начали посреди звука: считаем, что и до этого места было так же.
            self.history.extend(std::iter::repeat_n(held, span));
            self.sum = u64::from(held) * span as u64;
        } else {
            self.history.push_back(held);
            self.sum += u64::from(held);
            if let Some(oldest) = self.history.pop_front() {
                self.sum -= u64::from(oldest);
            }
        }
        let average = self.sum as f64 / span as f64;
        Some((1.0 - average / f64::from(FULL)) as f32)
    }
}

/// На какую долю убавить отсчёт, чтобы он не вышел за потолок.
fn reduction(peak: f32, ceiling: f32) -> u32 {
    if peak <= ceiling {
        return 0;
    }
    let share = 1.0 - f64::from(ceiling) / f64::from(peak);
    // Округление вверх: лучше тише на миллионную долю, чем выше потолка.
    (share * f64::from(FULL)).ceil() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// Множители для каждого отсчёта, кроме хвоста длиной в окно.
    fn gains(peaks: &[f32], ceiling: f32) -> Vec<f32> {
        let mut limiter = Limiter::new(RATE);
        let gains = peaks.iter().filter_map(|peak| limiter.push(*peak, ceiling));
        gains.collect()
    }

    #[test]
    fn quiet_sound_is_untouched_bit_for_bit() {
        assert!(gains(&[1.0; 2000], 1.0).iter().all(|gain| *gain == 1.0));
    }

    #[test]
    fn loud_places_fit_under_the_ceiling_without_a_step() {
        // Одиночный всплеск, плато и частокол: разные случаи для скользящего окна.
        let mut peaks = vec![0.5; 40_000];
        peaks[3000] = 3.0;
        peaks[8000..9000].fill(1.7);
        for index in (12_000..13_000).step_by(7) {
            peaks[index] = 1.0 + (index % 5) as f32;
        }
        for ceiling in [1.0, 0.891] {
            let gains = gains(&peaks, ceiling);
            for (index, (peak, gain)) in peaks.iter().zip(&gains).enumerate() {
                assert!(peak * gain <= ceiling + 1e-5, "{index}: {}", peak * gain);
            }
            let step = gains.windows(2).map(|pair| (pair[1] - pair[0]).abs());
            assert!(step.fold(0.0, f32::max) < 0.01, "громкость прыгнула");
            assert_eq!(gains[2000], 1.0, "до всплеска звук не тронут");
        }
    }

    #[test]
    fn volume_returns_exactly_to_normal() {
        let mut peaks = vec![0.2; RATE as usize * 4];
        peaks[100] = 8.0;
        assert_eq!(gains(&peaks, 1.0).last(), Some(&1.0));
    }
}
