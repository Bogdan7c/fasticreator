//! Зовёт ли нас карта. О поломке она сообщает не всегда: зависший звуковой сервер просто
//! перестаёт просить звук, и ошибки не будет никогда.
use std::time::{Duration, Instant};

/// Дольше этого живая карта не молчит: между её вызовами обычно сотые доли секунды, у самых
/// неторопливых — десятые. Настройкой не делаем: раньше начали бы бросать исправную карту, позже
/// человек дольше сидел бы в тишине без объяснений.
const LONGEST_SILENCE: Duration = Duration::from_secs(1);
/// Смотрят сюда каждые несколько миллисекунд. Больше этого проходит, только когда стоял сам поток
/// звука, а то и вся программа: такую остановку карте не засчитываем.
const LONGEST_GLANCE: Duration = Duration::from_millis(100);

pub(super) struct Pulse {
    /// Сколько вызовов карта сделала к прошлому взгляду.
    calls: u64,
    looked_at: Instant,
    /// Сколько она уже молчит.
    silence: Duration,
}

impl Pulse {
    pub(super) const fn new(now: Instant) -> Self {
        Self {
            calls: 0,
            looked_at: now,
            silence: Duration::ZERO,
        }
    }

    /// Замолчала ли карта насовсем. `calls` — сколько всего вызовов она сделала к `now`.
    pub(super) fn has_stopped(&mut self, calls: u64, now: Instant) -> bool {
        let glance = now.saturating_duration_since(self.looked_at);
        self.looked_at = now;
        self.silence = if calls == self.calls {
            self.silence + glance.min(LONGEST_GLANCE)
        } else {
            Duration::ZERO
        };
        self.calls = calls;
        self.silence >= LONGEST_SILENCE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Смотрит каждые `glance`, пока карта молчит. Через сколько её сочтут остановившейся.
    fn given_up_after(pulse: &mut Pulse, now: &mut Instant, glance: Duration) -> Duration {
        let since = *now;
        while !pulse.has_stopped(7, *now) {
            *now += glance;
        }
        *now - since
    }

    #[test]
    fn only_a_long_silence_means_the_card_has_stopped() {
        let mut now = Instant::now();
        let mut pulse = Pulse::new(now);
        // Неторопливая карта: четыре вызова в секунду.
        for call in 1..=7 {
            for _ in 0..25 {
                now += Duration::from_millis(10);
                assert!(!pulse.has_stopped(call, now), "вызов {call}");
            }
        }
        let often = given_up_after(&mut pulse, &mut now, Duration::from_millis(10));
        assert!(often <= LONGEST_SILENCE, "{often:?}");
        assert!(often >= LONGEST_SILENCE * 7 / 10, "{often:?}");
        // Карта ожила, а потом замерла вся программа: одного долгого взгляда мало.
        assert!(!pulse.has_stopped(8, now));
        assert!(!pulse.has_stopped(7, now));
        let frozen = given_up_after(&mut pulse, &mut now, Duration::from_secs(60));
        assert_eq!(frozen, Duration::from_secs(60) * 10);
    }
}
