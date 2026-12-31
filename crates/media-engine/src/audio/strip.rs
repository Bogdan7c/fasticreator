//! Полоса дорожки: громкость и баланс всего, что на дорожке звучит, и её индикатор.
use super::{
    levels::{Peaks, peaks_of, raise},
    ramp::{RAMP, Ramp},
};
use crate::{
    time::MediaTime,
    timeline::{AudioFormat, AudioTrack},
};
use std::ops::Range;

/// Дорожка, которая сейчас звучит.
#[derive(Default)]
pub(super) struct Strip {
    gains: Ramp<2>,
    /// Чьи пики накоплены и какие они.
    heard: Option<(u64, Peaks)>,
}

impl Strip {
    /// Следующий кусок не продолжает прошлый: громкости нарастать не от чего.
    pub(super) fn start_over(&mut self) {
        self.gains = Ramp::default();
    }

    /// Прибавляет к `target` звук дорожки. `sound` — сумма её клипов, начиная с отсчёта `start`; в пики идут только отсчёты из `metered`.
    /// Дорожка без описания звучит как есть.
    pub(super) fn add(
        &mut self,
        track: Option<&AudioTrack>,
        format: AudioFormat,
        (start, metered): (i64, &Range<i64>),
        sound: &mut [f32],
        target: &mut [f32],
    ) {
        let channels = usize::from(format.channels.max(1));
        if let Some(track) = track {
            let sides = track.balance.gains().map(|side| side * track.gain);
            // В одноканальном звуке сдвигать нечего.
            let gains = if channels == 1 {
                [track.gain; 2]
            } else {
                sides
            };
            if track.automation.is_flat() {
                self.gains.apply(gains, channels, start, sound);
            } else {
                // Кривая идёт короткими отрезками, и каждый плавно продолжает предыдущий.
                for (index, part) in sound.chunks_mut(RAMP * channels).enumerate() {
                    let from = start + (index * RAMP) as i64;
                    let end = from + (part.len() / channels) as i64;
                    let at = MediaTime::from_samples(end, format.sample_rate);
                    let automatic = track.automation.gain_at(at);
                    let gains = gains.map(|gain| gain * automatic);
                    self.gains.apply(gains, channels, from, part);
                }
            }
            let peaks = peaks_of(part_within(sound, channels, start, metered), channels);
            match &mut self.heard {
                Some((id, heard)) if *id == track.id => raise(heard, peaks),
                heard => *heard = Some((track.id, peaks)),
            }
        }
        for (sum, sample) in target.iter_mut().zip(sound) {
            *sum += *sample;
        }
    }

    /// Дорожку убрали вместе с её последним клипом. Он стихает с той громкостью, с которой звучал.
    pub(super) fn keep_gains(&mut self, format: AudioFormat, start: i64, sound: &mut [f32]) {
        let channels = usize::from(format.channels.max(1));
        self.gains.hold(channels, start, sound);
    }

    /// Пропускает кусок молчащей дорожки. Отвечает, пропущен ли он: дорожку, которую только что
    /// выключили, надо ещё раз прочитать и увести в тишину плавно.
    pub(super) fn skips(&mut self, track: Option<&AudioTrack>, start: i64, length: usize) -> bool {
        let skips =
            track.is_some_and(|track| track.gain == 0.0) && self.gains.is_silent_from(start);
        if skips {
            self.gains.skip_silence(start, length);
        }
        skips
    }

    /// Пики, накопленные с прошлого вопроса.
    pub(super) fn take_peaks(&mut self) -> Option<(u64, Peaks)> {
        self.heard.take()
    }
}

/// Часть звука, которая попала в `metered`. `start` — отсчёт, с которого он начинается.
fn part_within<'a>(
    sound: &'a [f32],
    channels: usize,
    start: i64,
    metered: &Range<i64>,
) -> &'a [f32] {
    let frames = sound.len() / channels;
    let place = |edge: i64| {
        let passed = edge.saturating_sub(start).max(0);
        usize::try_from(passed).unwrap_or(frames).min(frames) * channels
    };
    let (from, to) = (place(metered.start), place(metered.end));
    sound.get(from..to).unwrap_or_default()
}
