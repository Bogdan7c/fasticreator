//! Недавний вход графа. По нему эталон и вернувшаяся видеокарта восстанавливают своё состояние, не трогая
//! файлов.
use std::{collections::VecDeque, ops::Range};

pub(super) struct History {
    /// Отсчёты всех каналов вперемежку.
    samples: VecDeque<f32>,
    /// Номер первого из них.
    start: i64,
    channels: usize,
    /// Сколько отсчётов помнить самое большее.
    room: usize,
}

impl History {
    /// Память занимается сразу под всё, что понадобится.
    pub(super) fn new(room: usize, channels: usize) -> Self {
        Self {
            samples: VecDeque::with_capacity(room * channels),
            start: 0,
            channels,
            room,
        }
    }

    /// Начинает заново: первым придёт отсчёт `at`.
    pub(super) fn start_over(&mut self, at: i64) {
        self.samples.clear();
        self.start = at;
    }

    pub(super) fn places(&self) -> Range<i64> {
        self.start..self.start + (self.samples.len() / self.channels) as i64
    }

    pub(super) fn push(&mut self, sound: &[f32]) {
        let room = self.room * self.channels;
        // Кусок длиннее всей памяти бывает только при прогреве: помнится его конец.
        let extra = (self.samples.len() + sound.len()).saturating_sub(room);
        let old = extra.min(self.samples.len());
        self.samples.drain(..old);
        let fresh = &sound[extra - old..];
        self.samples.extend(fresh);
        self.start += (extra / self.channels) as i64;
    }

    /// Переписывает отсчёты `places` в `sound`. Чего в памяти нет, то тишина.
    pub(super) fn read(&self, places: Range<i64>, sound: &mut Vec<f32>) {
        sound.clear();
        let length = usize::try_from(places.end - places.start).unwrap_or(0) * self.channels;
        sound.resize(length, 0.0);
        let known = self.places();
        let (from, to) = (places.start.max(known.start), places.end.min(known.end));
        let Some(frames) = usize::try_from(to - from).ok().filter(|frames| *frames > 0) else {
            return;
        };
        let source = (from - known.start) as usize * self.channels;
        let target = (from - places.start) as usize * self.channels;
        let count = frames * self.channels;
        let known = self.samples.range(source..source + count);
        for (target, sample) in sound[target..target + count].iter_mut().zip(known) {
            *target = *sample;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_sound_is_kept_and_the_unknown_is_silence() {
        let mut history = History::new(4, 1);
        history.start_over(10);
        history.push(&[1.0, 2.0, 3.0]);
        history.push(&[4.0, 5.0]);
        assert_eq!(history.places(), 11..15);
        let mut sound = Vec::new();
        history.read(9..13, &mut sound);
        assert_eq!(sound, [0.0, 0.0, 2.0, 3.0]);
        history.push(&[6.0, 7.0, 8.0, 9.0, 10.0]);
        assert_eq!(history.places(), 16..20);
        history.read(18..21, &mut sound);
        assert_eq!(sound, [9.0, 10.0, 0.0]);
    }
}
