//! Общий выход: громкость всего монтажа, лимитер и индикатор.
//!
//! Лимитеру нужен звук чуть вперёд, поэтому выход читает сведение с опережением и хранит
//! разницу у себя. Для получателя звук остаётся на своём месте до отсчёта.
use super::{
    levels::{Loudness, Peaks, SoundLevels, peaks_of, raise},
    limiter::Limiter,
    loudness::LoudnessMeter,
    ramp::Ramp,
    true_peak::TruePeak,
};
use crate::timeline::{AudioFormat, MasterOutput};
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Master {
    run: Option<Run>,
    peaks: Peaks,
    /// Самый маленький множитель лимитера с прошлого вопроса.
    lowest_gain: Option<f32>,
    /// Звучало ли что-нибудь с прошлого вопроса о показаниях.
    is_measured: bool,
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
    peaks: PeakFinder,
    limiter: Limiter,
    loudness: LoudnessMeter,
}

/// На сколько отсчётов выход читает вперёд: столько нужно лимитеру и поиску пиков вместе.
pub(crate) fn lookahead(sample_rate: u32) -> usize {
    Limiter::lookahead(sample_rate) + TruePeak::DELAY
}

/// Пики сведённого звука для лимитера.
struct PeakFinder {
    channels: Vec<TruePeak>,
    /// Пики самих отсчётов, пока волна вокруг них ещё не восстановлена.
    samples: VecDeque<f32>,
}

impl PeakFinder {
    fn new(channels: usize) -> Self {
        Self {
            channels: vec![TruePeak::new(); channels],
            samples: VecDeque::new(),
        }
    }

    /// Принимает отсчёт всех каналов. Отвечает пиком отсчёта, который был на
    /// [`TruePeak::DELAY`] раньше; в самом начале отвечать нечем.
    fn push(&mut self, frame: &[f32], ceiling: f32) -> Option<f32> {
        let sample = frame.iter().fold(0f32, |peak, value| peak.max(value.abs()));
        self.samples.push_back(sample);
        for (value, channel) in frame.iter().zip(&mut self.channels) {
            channel.push(*value);
        }
        if self.samples.len() <= TruePeak::DELAY {
            return None;
        }
        let sample = self.samples.pop_front()?;
        // Потолок ниже предела просят ради запаса, а он считается по волне. На самом пределе
        // звук, который в него помещается, обязан остаться прежним до бита.
        Some(if ceiling < 1.0 {
            let waves = self.channels.iter().map(TruePeak::peak);
            waves.fold(sample, f32::max)
        } else {
            sample
        })
    }
}

impl Run {
    fn new(format: AudioFormat, start: i64) -> Self {
        Self {
            format,
            next_sample: start,
            ahead: Vec::new(),
            gains: Vec::new(),
            volume: Ramp::default(),
            peaks: PeakFinder::new(usize::from(format.channels.max(1))),
            limiter: Limiter::new(format.sample_rate),
            loudness: LoudnessMeter::new(format),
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
        let lookahead = lookahead(self.format.sample_rate) * channels;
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
            if let Some(peak) = self.peaks.push(frame, settings.ceiling) {
                self.gains.extend(self.limiter.push(peak, settings.ceiling));
            }
        }
    }
}

impl Master {
    /// Забывает звук, прочитанный вперёд: дальше сведение читается с начала.
    pub(super) fn start_over(&mut self) {
        self.run = None;
    }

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
        run.loudness.push(target);
        self.is_measured = true;
        raise(&mut self.peaks, peaks_of(target, channels));
    }

    /// Показания общего выхода с прошлого вопроса; дорожки допишет тот, кто их сводит.
    pub(super) fn take_levels(&mut self) -> SoundLevels {
        let gain = self.lowest_gain.take().unwrap_or(1.0);
        // Громкость с начала считается по всей истории, поэтому только когда о ней спросили.
        let measured = self.run.as_ref().filter(|_| self.is_measured);
        let loudness = measured.map(|run| Loudness {
            short_term: run.loudness.short_term(),
            integrated: run.loudness.integrated(),
        });
        self.is_measured = false;
        let reduction_db = -20.0 * gain.max(f32::MIN_POSITIVE).log10();
        SoundLevels {
            output: std::mem::take(&mut self.peaks),
            reduction_db: reduction_db.max(0.0),
            loudness: loudness.unwrap_or_default(),
            tracks: Vec::new(),
        }
    }
}
