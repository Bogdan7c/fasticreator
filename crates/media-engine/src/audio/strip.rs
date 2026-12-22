//! Полоса дорожки: громкость и баланс всего, что на дорожке звучит, и её индикатор.
use super::{
    levels::{Peaks, peaks_of, raise},
    ramp::Ramp,
};
use crate::timeline::AudioTrack;

/// Дорожка, которая сейчас звучит.
#[derive(Default)]
pub(super) struct Strip {
    gains: Ramp<2>,
    /// Чьи пики накоплены и какие они.
    heard: Option<(u64, Peaks)>,
}

impl Strip {
    /// Прибавляет к `target` звук дорожки. `sound` — сумма её клипов, начиная с отсчёта `start`.
    /// Дорожка без описания звучит как есть.
    pub(super) fn add(
        &mut self,
        track: Option<&AudioTrack>,
        channels: usize,
        start: i64,
        sound: &mut [f32],
        target: &mut [f32],
    ) {
        if let Some(track) = track {
            let sides = track.balance.gains().map(|side| side * track.gain);
            // В одноканальном звуке сдвигать нечего.
            let gains = if channels == 1 {
                [track.gain; 2]
            } else {
                sides
            };
            self.gains.apply(gains, channels, start, sound);
            let peaks = peaks_of(sound, channels);
            match &mut self.heard {
                Some((id, heard)) if *id == track.id => raise(heard, peaks),
                heard => *heard = Some((track.id, peaks)),
            }
        }
        for (sum, sample) in target.iter_mut().zip(sound) {
            *sum += *sample;
        }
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
