//! Настоящий пик: волна между отсчётами поднимается выше самих отсчётов.
//!
//! На выходе у слушателя звук снова становится непрерывным, а сжатие в AAC сдвигает отсчёты,
//! поэтому запас до предела считают по волне, восстановленной между ними.

/// Во сколько раз чаще смотреть на волну.
const PHASES: usize = 4;
/// Соседей с каждой стороны, по которым волна восстанавливается.
const REACH: usize = 6;
const TAPS: usize = 2 * REACH;

/// Ищет пик одного канала.
#[derive(Clone)]
pub(super) struct TruePeak {
    weights: [[f32; TAPS]; PHASES],
    /// Последние отсчёты, новый в конце. Пусто, пока звука ещё не было.
    recent: Option<[f32; TAPS]>,
}

impl TruePeak {
    pub(super) const DELAY: usize = REACH;

    pub(super) fn new() -> Self {
        let mut weights = [[0.0; TAPS]; PHASES];
        for (phase, weights) in weights.iter_mut().enumerate() {
            let shift = phase as f64 / PHASES as f64;
            for (tap, weight) in weights.iter_mut().enumerate() {
                // Расстояние от соседа до точки между отсчётами.
                let apart = tap as f64 + 1.0 - REACH as f64 - shift;
                *weight = (sinc(apart) * window(apart / REACH as f64)) as f32;
            }
            let sum: f32 = weights.iter().sum();
            weights.iter_mut().for_each(|weight| *weight /= sum);
        }
        Self {
            weights,
            recent: None,
        }
    }

    /// Принимает следующий отсчёт.
    pub(super) fn push(&mut self, sample: f32) {
        // Начали посреди звука: считаем, что и до этого места было так же. Иначе первый
        // отсчёт выглядел бы скачком из тишины, а у скачка волна выше.
        let recent = self.recent.get_or_insert([sample; TAPS]);
        recent.rotate_left(1);
        recent[TAPS - 1] = sample;
    }

    /// Пик волны вокруг отсчёта, который был на [`TruePeak::DELAY`] раньше последнего.
    pub(super) fn peak(&self) -> f32 {
        let recent = self.recent.unwrap_or_default();
        self.weights.iter().fold(0.0, |peak: f32, weights| {
            let pairs = weights.iter().zip(&recent);
            let value: f32 = pairs.map(|(weight, sample)| weight * sample).sum();
            peak.max(value.abs())
        })
    }
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        1.0
    } else {
        let turn = std::f64::consts::PI * x;
        turn.sin() / turn
    }
}

/// Плавно сводит к нулю вклад дальних соседей.
fn window(share: f64) -> f64 {
    if share.abs() >= 1.0 {
        0.0
    } else {
        (std::f64::consts::FRAC_PI_2 * share).cos().powi(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Четверть частоты со сдвигом: отсчёты видят 0,707, а волна доходит до единицы.
    #[test]
    fn the_wave_between_samples_is_seen() {
        let mut meter = TruePeak::new();
        let peak = (0..400).fold(0f32, |peak, index| {
            let turn = std::f64::consts::FRAC_PI_2 * (f64::from(index) + 0.5);
            meter.push(turn.sin() as f32);
            let found = meter.peak();
            if index < 20 { peak } else { peak.max(found) }
        });
        assert!((0.97..1.03).contains(&peak), "{peak}");
    }

    #[test]
    fn a_lone_sample_is_found_after_the_delay() {
        let mut meter = TruePeak::new();
        let found: Vec<f32> = (0..30)
            .map(|index| {
                meter.push(if index == 10 { 0.8 } else { 0.0 });
                meter.peak()
            })
            .collect();
        let highest = found.iter().copied().fold(0.0, f32::max);
        assert!((highest - 0.8).abs() < 0.01);
        assert_eq!(found[10 + TruePeak::DELAY], highest);
    }

    #[test]
    fn starting_inside_a_sound_is_not_a_jump() {
        let mut meter = TruePeak::new();
        for _ in 0..20 {
            meter.push(0.7);
            assert!((meter.peak() - 0.7).abs() < 1e-5, "{}", meter.peak());
        }
    }
}
