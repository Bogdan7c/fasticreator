//! Как звук доходит до карты: счётчики пропусков и перекладок и место, до которого карта уже дошла.
use std::time::Duration;

/// Что карта сделала со звуком. Счётчики растут, пока жив проигрыватель, и переживают смену карты.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CardReport {
    /// Сколько раз карта попросила больше звука, чем было готово.
    pub shortages: u64,
    /// Сколько отсчётов из-за этого прозвучало тишиной.
    pub missing_frames: u64,
    /// Сколько пропусков заметила сама карта: её буфер опустел раньше, чем нас позвали.
    pub xruns: u64,
    /// Сколько раз система сама перевела звук на другое устройство.
    pub reroutes: u64,
    /// Сколько раз пропавшую карту удалось вернуть посреди игры.
    pub returns: u64,
    /// Система не дала потоку карты повышенного приоритета. Звук идёт, но под нагрузкой уязвимее.
    pub is_realtime_denied: bool,
    /// Сколько раз звук переложили на пути от микшера.
    pub hauled: Hauled,
    /// Через сколько прозвучит то, что карта взяла последним, по её собственным словам. Звуковой сервер может держать и своё, о чём карта не
    /// знает. `None` — она ещё ничего не брала.
    pub named_latency: Option<Duration>,
    /// Что играет сейчас. `None` — карта ещё ничего не играла или готовится к новому запуску.
    pub run: Option<PlayedRun>,
}

/// Перекладки звука после микшера, в отсчётах. Каждый сыгранный отсчёт перекладывают дважды: в запас и из запаса в буфер карты. Что с ним
/// делают дальше система и устройство, отсюда не видно.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hauled {
    pub into_stock: u64,
    /// Здесь же отсчёт умножают на громкость края и раздают по каналам карты.
    pub into_card: u64,
}

impl Hauled {
    /// Сколько всего отсчётов переложили, считая каждую перекладку.
    pub const fn copies(&self) -> u64 {
        self.into_stock + self.into_card
    }
}

/// Отсчёты одного запуска, которые карта уже забрала.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayedRun {
    /// Номер запуска: растёт с каждым пуском и прыжком.
    pub start: u64,
    /// Отсчёт монтажа, с которого пошёл запуск, в частоте `sample_rate`.
    pub first_frame: i64,
    /// Частота карты: у монтажа она бывает другая.
    pub sample_rate: u32,
    /// Скорость игры; назад — меньше нуля.
    pub rate: f64,
    /// Сколько отсчётов карта забрала с начала запуска.
    pub frames: u64,
}

impl PlayedRun {
    /// Отсчёт монтажа, до которого карта дошла. На обычной скорости точен, на другой округлён.
    pub fn place(&self) -> i64 {
        let passed = if self.rate == 1.0 {
            self.frames as i64
        } else {
            (self.frames as f64 * self.rate).round() as i64
        };
        self.first_frame.saturating_add(passed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_follows_the_speed_and_stays_exact_at_the_usual_one() {
        let run = |rate, frames| PlayedRun {
            start: 1,
            first_frame: 1000,
            sample_rate: 48_000,
            rate,
            frames,
        };
        assert_eq!(run(1.0, 7).place(), 1007);
        assert_eq!(run(-2.0, 7).place(), 986);
        // Дробь двойной точности такого числа уже не вместила бы.
        let far = (1 << 53) + 1;
        assert_eq!(run(1.0, far).place(), 1000 + far as i64);
    }
}
