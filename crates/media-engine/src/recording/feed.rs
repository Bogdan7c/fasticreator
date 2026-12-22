//! Часть записи, которая живёт внутри вызова звуковой карты: не ждёт и не выделяет память.
use crate::error::EngineError;
use cpal::{FromSample, Sample};
use rtrb::Producer;
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Что вызов карты сообщает потоку записи.
#[derive(Debug, Default)]
pub(super) struct Gauge {
    started: OnceLock<Instant>,
    /// Карта потеряла кусок звука: сколько именно, покажет время следующего куска.
    skipped: AtomicBool,
    failure: OnceLock<EngineError>,
}

impl Gauge {
    /// Когда прозвучал первый записанный отсчёт.
    pub(super) fn started(&self) -> Option<Instant> {
        self.started.get().copied()
    }

    pub(super) fn failure(&self) -> Option<EngineError> {
        self.failure.get().cloned()
    }

    pub(super) fn note_skip(&self) {
        self.skipped.store(true, Ordering::Release);
    }

    /// Запоминается первая причина: остальные обычно её следствия.
    pub(super) fn note_failure(&self, error: EngineError) {
        let _ = self.failure.set(error);
    }
}

/// Сводит звук карты в один канал и складывает в буфер. Голос — это один источник, а у многих
/// карт микрофон слышен только слева: в стерео он и на монтаже звучал бы в одно ухо.
pub(super) struct Feed {
    producer: Producer<f32>,
    gauge: Arc<Gauge>,
    sample_rate: u32,
    channels: usize,
    /// Сколько отсчётов потеряно и ещё не заменено тишиной.
    missed: usize,
    /// Когда должен прозвучать следующий отсчёт.
    expected: Option<Instant>,
}

impl Feed {
    pub(super) fn new(
        producer: Producer<f32>,
        gauge: Arc<Gauge>,
        sample_rate: u32,
        channels: u16,
    ) -> Self {
        Self {
            producer,
            gauge,
            sample_rate,
            channels: usize::from(channels.max(1)),
            missed: 0,
            expected: None,
        }
    }

    /// Принимает кусок, первый отсчёт которого прозвучал в `captured`.
    pub(super) fn accept<T>(&mut self, input: &[T], captured: Instant)
    where
        T: Sample,
        f32: FromSample<T>,
    {
        let frames = input.len() / self.channels;
        if frames == 0 {
            return;
        }
        self.gauge.started.get_or_init(|| captured);
        let rate = f64::from(self.sample_rate);
        if self.gauge.skipped.swap(false, Ordering::AcqRel)
            && let Some(expected) = self.expected
        {
            // Без замены пропуска весь звук после него уехал бы раньше картинки.
            let gap = captured.saturating_duration_since(expected);
            self.missed += (gap.as_secs_f64() * rate).round() as usize;
        }
        self.expected = Some(captured + Duration::from_secs_f64(frames as f64 / rate));

        while self.missed > 0 && self.producer.push(0.0).is_ok() {
            self.missed -= 1;
        }
        for frame in input.chunks_exact(self.channels) {
            // Порядок важен: пока не вписана вся тишина, новый звук тоже считается потерянным.
            if self.missed > 0 || self.producer.push(mono(frame)).is_err() {
                self.missed += 1;
            }
        }
    }
}

/// Среднее первых двух каналов; у карт с большим числом входов остальные обычно не микрофон.
fn mono<T>(frame: &[T]) -> f32
where
    T: Sample,
    f32: FromSample<T>,
{
    let heard = &frame[..frame.len().min(2)];
    let sum: f32 = heard.iter().map(|sample| f32::from_sample(*sample)).sum();
    let mean = sum / heard.len() as f32;
    if mean.is_finite() { mean } else { 0.0 }
}
