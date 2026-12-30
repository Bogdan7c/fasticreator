//! Последние мгновения звука, который ушёл к звуковой карте. Память занимает тот, кто ленту завёл, и заранее: поток звука не
//! выделяет ничего и никого не ждёт. Ленту держат — кусок пропускается и посчитан.
use std::{
    fmt,
    sync::{
        Mutex, PoisonError, TryLockError,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

/// Снятый участок.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeardSound {
    pub sample_rate: u32,
    pub channels: u32,
    /// Отсчёты подряд, каналы вперемежку.
    pub samples: Vec<f32>,
    /// Когда свели последний из них. Слышно его позже — на столько, сколько было в буфере карты.
    pub until: Option<Instant>,
    /// Кусков, которые в ленту не попали.
    pub missed: u64,
}

pub struct SoundTape {
    tape: Mutex<Tape>,
    missed: AtomicU64,
}

struct Tape {
    samples: Vec<f32>,
    /// Место следующего отсчёта.
    next: usize,
    /// Сколько отсчётов уже легло, но не больше длины ленты.
    filled: usize,
    sample_rate: u32,
    channels: u32,
    until: Option<Instant>,
}

/// Лента — вещь, а не значение: два одинаковых заказа на снимки ведут в одну и ту же.
impl PartialEq for SoundTape {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl fmt::Debug for SoundTape {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SoundTape")
    }
}

impl SoundTape {
    /// Лента на столько отсчётов вместе со всеми каналами. Вся память занимается здесь.
    pub fn of(samples: usize) -> Self {
        Self {
            tape: Mutex::new(Tape {
                samples: vec![0.0; samples],
                next: 0,
                filled: 0,
                sample_rate: 0,
                channels: 0,
                until: None,
            }),
            missed: AtomicU64::new(0),
        }
    }

    pub fn bytes(&self) -> u64 {
        let tape = self.tape.lock().unwrap_or_else(PoisonError::into_inner);
        (tape.samples.len() * size_of::<f32>()) as u64
    }

    /// Кладёт сведённый кусок. Зовёт поток звука: занятую ленту он не ждёт.
    pub fn hear(&self, block: &[f32], (sample_rate, channels): (u32, u32), at: Instant) {
        let mut tape = match self.tape.try_lock() {
            Ok(tape) => tape,
            Err(TryLockError::Poisoned(tape)) => tape.into_inner(),
            Err(TryLockError::WouldBlock) => {
                self.missed.fetch_add(1, Ordering::Relaxed);
                return;
            }
        };
        if (tape.sample_rate, tape.channels) != (sample_rate, channels) {
            // Другая карта: отсчёты разной частоты в одном куске ничего не значат.
            (tape.sample_rate, tape.channels) = (sample_rate, channels);
            (tape.next, tape.filled) = (0, 0);
        }
        tape.put(block);
        tape.until = Some(at);
    }

    /// Всё, что в ленте есть, по порядку. Лента при этом остаётся.
    pub fn heard(&self) -> HeardSound {
        let tape = self.tape.lock().unwrap_or_else(PoisonError::into_inner);
        let length = tape.samples.len();
        let first = if tape.filled < length { 0 } else { tape.next };
        let samples = (0..tape.filled).map(|place| tape.samples[(first + place) % length]);
        HeardSound {
            sample_rate: tape.sample_rate,
            channels: tape.channels,
            samples: samples.collect(),
            until: tape.until,
            missed: self.missed.load(Ordering::Relaxed),
        }
    }
}

impl Tape {
    fn put(&mut self, block: &[f32]) {
        let length = self.samples.len();
        if length == 0 {
            return;
        }
        // От куска длиннее ленты остаётся его конец.
        let block = &block[block.len().saturating_sub(length)..];
        let before_edge = block.len().min(length - self.next);
        let (first, second) = block.split_at(before_edge);
        self.samples[self.next..self.next + first.len()].copy_from_slice(first);
        self.samples[..second.len()].copy_from_slice(second);
        self.next = (self.next + block.len()) % length;
        self.filled = (self.filled + block.len()).min(length);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(length: usize, blocks: &[&[f32]]) -> Vec<f32> {
        let tape = SoundTape::of(length);
        for block in blocks {
            tape.hear(block, (48_000, 2), Instant::now());
        }
        tape.heard().samples
    }

    #[test]
    fn the_tape_keeps_the_last_samples_in_order() {
        assert_eq!(heard(6, &[&[1.0, 2.0], &[3.0, 4.0]]), [1.0, 2.0, 3.0, 4.0]);
        let long: &[&[f32]] = &[&[1.0, 2.0, 3.0, 4.0], &[5.0, 6.0, 7.0, 8.0]];
        assert_eq!(heard(6, long), [3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
        assert_eq!(heard(2, long), [7.0, 8.0], "кусок длиннее ленты");
        assert_eq!(heard(0, long), Vec::<f32>::new());
    }

    #[test]
    fn another_card_starts_the_tape_over() {
        let tape = SoundTape::of(4);
        tape.hear(&[1.0, 2.0], (48_000, 2), Instant::now());
        tape.hear(&[3.0], (44_100, 1), Instant::now());
        let heard = tape.heard();
        assert_eq!((heard.sample_rate, heard.samples), (44_100, vec![3.0]));
    }

    /// Поток звука не ждёт того, кто ленту читает: кусок пропускается, и это видно.
    #[test]
    fn a_busy_tape_loses_the_block_and_counts_it() {
        let tape = SoundTape::of(4);
        let reading = tape.tape.lock().unwrap();
        tape.hear(&[1.0], (48_000, 1), Instant::now());
        drop(reading);
        let heard = tape.heard();
        assert_eq!((heard.samples.len(), heard.missed), (0, 1));
    }
}
