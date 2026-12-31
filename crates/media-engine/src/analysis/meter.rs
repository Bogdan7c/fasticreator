//! Измеряет готовый звук: пики, настоящий пик волны и частоты по времени.
//!
//! Частоты считает тот же [`BandMeter`], которым редактор слушает звук для движения и инструментов.
use super::{BandMeter, SoundBands};
use crate::{audio::TruePeak, timeline::AudioFormat};

/// Что узнали об отрезке.
#[derive(Clone, Debug)]
pub struct MeasuredSound {
    /// Самый громкий отсчёт в каждой равной части отрезка: 1 — предел цифрового звука.
    pub peaks: Vec<f32>,
    /// Самое высокое место волны между отсчётами.
    pub true_peak: f32,
    pub bands: SoundBands,
}

/// Слушает отрезок кусок за куском.
pub struct SoundMeter {
    channels: usize,
    /// Отсчётов в одной части.
    length: usize,
    counted: usize,
    highest: f32,
    peaks: Vec<f32>,
    waves: Vec<TruePeak>,
    true_peak: f32,
    bands: BandMeter,
}

impl SoundMeter {
    /// `frames` отсчётов делятся на `parts` частей. Меньше отсчёта часть не бывает.
    pub fn new(format: AudioFormat, frames: usize, parts: usize) -> Self {
        let channels = usize::from(format.channels.max(1));
        Self {
            channels,
            length: frames.div_ceil(parts.max(1)).max(1),
            counted: 0,
            highest: 0.0,
            peaks: Vec::new(),
            waves: vec![TruePeak::new(); channels],
            true_peak: 0.0,
            bands: BandMeter::new(format),
        }
    }

    /// Каналы идут вперемежку.
    pub fn push(&mut self, samples: &[f32]) {
        for frame in samples.chunks_exact(self.channels) {
            for (wave, sample) in self.waves.iter_mut().zip(frame) {
                wave.push(*sample);
                self.true_peak = self.true_peak.max(wave.peak());
                self.highest = self.highest.max(sample.abs());
            }
            self.bands.push(frame);
            self.counted += 1;
            if self.counted == self.length {
                self.close();
            }
        }
    }

    fn close(&mut self) {
        self.peaks.push(std::mem::take(&mut self.highest));
        self.counted = 0;
    }

    pub fn finish(mut self) -> MeasuredSound {
        if self.counted > 0 {
            self.close();
        }
        // Конец волны виден, только когда за ним что-то есть.
        for wave in &mut self.waves {
            for _ in 0..TruePeak::DELAY {
                wave.push(0.0);
                self.true_peak = self.true_peak.max(wave.peak());
            }
        }
        let sample_peak = self.peaks.iter().copied().fold(0.0, f32::max);
        MeasuredSound {
            peaks: self.peaks,
            // Волна проходит через сами отсчёты, и ниже их её пик не бывает.
            true_peak: self.true_peak.max(sample_peak),
            bands: self.bands.finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const FORMAT: AudioFormat = AudioFormat {
        sample_rate: 48_000,
        channels: 2,
    };

    /// Тон слева, справа тишина: пик, часть и частота названы верно.
    #[test]
    fn a_tone_is_measured_in_its_own_place() {
        let mut meter = SoundMeter::new(FORMAT, 48_000, 4);
        for frame in 0..48_000 {
            let is_loud = frame >= 24_000;
            let tone = (TAU * 1_000.0 * frame as f32 / 48_000.0).sin() * 0.5;
            meter.push(&[if is_loud { tone } else { 0.0 }, 0.0]);
        }
        let heard = meter.finish();
        assert_eq!(heard.peaks.len(), 4);
        assert_eq!(heard.peaks[..2], [0.0, 0.0]);
        assert!(
            heard.peaks[2..]
                .iter()
                .all(|peak| (peak - 0.5).abs() < 1e-3)
        );
        assert!((heard.true_peak - 0.5).abs() < 0.01, "{}", heard.true_peak);
        let bands = heard.bands.averages(0.75..1.0);
        let loudest = bands
            .iter()
            .max_by(|one, other| one.power.total_cmp(&other.power))
            .unwrap();
        let own = loudest.from_hertz..loudest.to_hertz;
        assert!(own.contains(&1_000.0), "{loudest:?}");
        let before = heard.bands.averages(0.0..0.25);
        assert!(before.iter().all(|band| band.power < 1e-9));
    }

    /// Волна между отсчётами выше самих отсчётов: тон в четверть частоты, сдвинутый на восьмую оборота.
    #[test]
    fn the_wave_between_samples_is_seen() {
        let mut meter = SoundMeter::new(FORMAT, 4_800, 1);
        for frame in 0..4_800 {
            let sample = (TAU * (0.25 * frame as f32 + 0.125)).sin();
            meter.push(&[sample, sample]);
        }
        let heard = meter.finish();
        assert!((heard.peaks[0] - 0.707).abs() < 0.001);
        assert!(heard.true_peak > 0.95, "{}", heard.true_peak);
    }
}
