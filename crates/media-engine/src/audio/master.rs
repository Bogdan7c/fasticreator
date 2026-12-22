//! Общий выход: громкость всего монтажа, лимитер и индикатор.
//!
//! Лимитеру нужен звук чуть вперёд, поэтому выход читает сведение с опережением и хранит
//! разницу у себя. Для получателя звук остаётся на своём месте до отсчёта.
use super::{
    levels::{Peaks, peaks_of, raise},
    limiter::Limiter,
    ramp::Ramp,
};
use crate::timeline::{AudioFormat, MasterOutput};

#[derive(Default)]
pub(super) struct Master {
    run: Option<Run>,
    peaks: Peaks,
    /// Самый маленький множитель лимитера с прошлого вопроса.
    lowest_gain: Option<f32>,
}

/// Непрерывное чтение с одного места.
struct Run {
    format: AudioFormat,
    /// Отсчёт, который уйдёт получателю следующим.
    next_sample: i64,
    /// Сведённый звук от `next_sample` вперёд.
    ahead: Vec<f32>,
    /// Множители лимитера для начала `ahead`.
    gains: Vec<f32>,
    volume: Ramp<1>,
    limiter: Limiter,
}

impl Run {
    fn new(format: AudioFormat, start: i64) -> Self {
        Self {
            format,
            next_sample: start,
            ahead: Vec::new(),
            gains: Vec::new(),
            volume: Ramp::default(),
            limiter: Limiter::new(format.sample_rate),
        }
    }

    /// Дочитывает сведение настолько, чтобы хватило на `length` значений и на взгляд вперёд.
    fn read_ahead(
        &mut self,
        settings: MasterOutput,
        length: usize,
        mut pull: impl FnMut(i64, &mut [f32]),
    ) {
        let channels = usize::from(self.format.channels.max(1));
        let lookahead = Limiter::lookahead(self.format.sample_rate) * channels;
        let known = self.ahead.len();
        let missing = (length + lookahead).saturating_sub(known);
        if missing == 0 {
            return;
        }
        let at = self.next_sample + (known / channels) as i64;
        self.ahead.resize(known + missing, 0.0);
        let fresh = &mut self.ahead[known..];
        pull(at, fresh);
        self.volume.apply([settings.gain], channels, at, fresh);
        for frame in fresh.chunks_exact(channels) {
            let peak = frame.iter().fold(0f32, |peak, value| peak.max(value.abs()));
            self.gains.extend(self.limiter.push(peak, settings.ceiling));
        }
    }
}

impl Master {
    /// Заполняет `target` готовым звуком с отсчёта `start`. `pull` отдаёт сведение с места,
    /// которое ему назовут.
    pub(super) fn read(
        &mut self,
        settings: MasterOutput,
        format: AudioFormat,
        start: i64,
        target: &mut [f32],
        pull: impl FnMut(i64, &mut [f32]),
    ) {
        let continues = |run: &Run| run.format == format && run.next_sample == start;
        let run = match self.run.take().filter(continues) {
            Some(run) => self.run.insert(run),
            None => self.run.insert(Run::new(format, start)),
        };
        let channels = usize::from(format.channels.max(1));
        run.read_ahead(settings, target.len(), pull);
        let frames = target.len() / channels;
        let ready = run.ahead.drain(..frames * channels);
        for (value, ready) in target.iter_mut().zip(ready) {
            *value = ready;
        }
        for (frame, gain) in target
            .chunks_exact_mut(channels)
            .zip(run.gains.drain(..frames))
        {
            for value in frame {
                // Прижатие убирает только погрешность округления: главное сделал множитель.
                *value = (*value * gain).clamp(-settings.ceiling, settings.ceiling);
            }
            self.lowest_gain = Some(self.lowest_gain.map_or(gain, |lowest| lowest.min(gain)));
        }
        run.next_sample += frames as i64;
        raise(&mut self.peaks, peaks_of(target, channels));
    }

    /// Пики выхода и убавление лимитера в децибелах с прошлого вопроса.
    pub(super) fn take_levels(&mut self) -> (Peaks, f32) {
        let gain = self.lowest_gain.take().unwrap_or(1.0);
        let reduction_db = -20.0 * gain.max(f32::MIN_POSITIVE).log10();
        (std::mem::take(&mut self.peaks), reduction_db.max(0.0))
    }
}
