//! Громкость, которую крутят прямо во время звучания: переход к новому значению без щелчка.

/// За сколько отсчётов громкость доходит до нового значения (около 5 мс).
pub(super) const RAMP: usize = 256;

/// Множители каналов, помнящие, на чём остановились.
pub(super) struct Ramp<const CHANNELS: usize> {
    current: [f32; CHANNELS],
    /// Отсчёт, на котором кончился прошлый кусок. После прыжка переходить не от чего.
    next_sample: Option<i64>,
}

impl<const CHANNELS: usize> Default for Ramp<CHANNELS> {
    fn default() -> Self {
        Self {
            current: [1.0; CHANNELS],
            next_sample: None,
        }
    }
}

impl<const CHANNELS: usize> Ramp<CHANNELS> {
    /// Тихо ли будет весь кусок с отсчёта `start`, если нужна тишина: затухать уже нечему.
    pub(super) fn is_silent_from(&self, start: i64) -> bool {
        self.next_sample != Some(start) || self.current == [0.0; CHANNELS]
    }

    /// Кусок, который никто не читал: он молчит. После него звук нарастёт с нуля.
    pub(super) fn skip_silence(&mut self, start: i64, length: usize) {
        self.current = [0.0; CHANNELS];
        self.next_sample = Some(start + length as i64);
    }

    /// Умножает кусок на те же множители, что и прошлый. После прыжка звук остаётся как есть.
    pub(super) fn hold(&mut self, channels: usize, start: i64, sound: &mut [f32]) {
        if self.next_sample == Some(start) {
            self.apply(self.current, channels, start, sound);
        }
    }

    /// Умножает кусок на `wanted`. Каналам сверх известных достаётся последний множитель.
    pub(super) fn apply(
        &mut self,
        wanted: [f32; CHANNELS],
        channels: usize,
        start: i64,
        sound: &mut [f32],
    ) {
        let length = sound.len() / channels;
        let from = if self.next_sample == Some(start) {
            self.current
        } else {
            wanted
        };
        self.current = wanted;
        self.next_sample = Some(start + length as i64);
        let steps = if from == wanted { 0 } else { RAMP.min(length) };
        for (index, frame) in sound.chunks_exact_mut(channels).enumerate() {
            let share = if index < steps {
                (index + 1) as f32 / steps as f32
            } else {
                1.0
            };
            for (channel, sample) in frame.iter_mut().enumerate() {
                let channel = channel.min(CHANNELS - 1);
                *sample *= from[channel] + (wanted[channel] - from[channel]) * share;
            }
        }
    }
}
