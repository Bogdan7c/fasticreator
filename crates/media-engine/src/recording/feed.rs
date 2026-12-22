//! Часть записи, которая живёт внутри вызова звуковой карты: не ждёт и не выделяет память.
use crate::error::EngineError;
use cpal::{FromSample, Sample};
use rtrb::Producer;
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Что вызов карты сообщает потоку записи.
#[derive(Debug, Default)]
pub(super) struct Gauge {
    /// Начало записи по первому ответу карты.
    first_answer: OnceLock<Instant>,
    /// На сколько наносекунд раньше оно было на самом деле.
    earlier_by: AtomicU64,
    /// Карта потеряла кусок звука: сколько именно, покажет время следующего куска.
    skipped: AtomicBool,
    failure: OnceLock<EngineError>,
}

impl Gauge {
    /// Когда прозвучал первый записанный отсчёт.
    pub(super) fn started(&self) -> Option<Instant> {
        let first = *self.first_answer.get()?;
        let earlier = Duration::from_nanos(self.earlier_by.load(Ordering::Acquire));
        first.checked_sub(earlier)
    }

    /// Уточняет начало записи. Карта может только опоздать с ответом, поэтому верна самая
    /// ранняя оценка.
    fn refine_start(&self, estimate: Instant) {
        let first = *self.first_answer.get_or_init(|| estimate);
        let earlier = first.saturating_duration_since(estimate).as_nanos();
        let earlier = u64::try_from(earlier).unwrap_or(0);
        self.earlier_by.fetch_max(earlier, Ordering::AcqRel);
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
    /// Сколько отсчётов уже пришло, пока начало записи ещё уточняется.
    settling: Option<u32>,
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
            settling: Some(0),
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
        let rate = f64::from(self.sample_rate);
        self.settle(frames, captured);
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

    /// Уточняет начало записи по кускам первой секунды. Дальше нельзя: часы карты и компьютера
    /// понемногу расходятся, и за час набежала бы заметная разница.
    fn settle(&mut self, frames: usize, captured: Instant) {
        let Some(known) = self.settling else {
            return;
        };
        // После потерянного куска счёт отсчётов уже не говорит о времени.
        if known >= self.sample_rate || self.gauge.skipped.load(Ordering::Acquire) {
            self.settling = None;
            return;
        }
        let passed = Duration::from_secs_f64(f64::from(known) / f64::from(self.sample_rate));
        if let Some(estimate) = captured.checked_sub(passed) {
            self.gauge.refine_start(estimate);
        }
        self.settling = Some(known.saturating_add(u32::try_from(frames).unwrap_or(u32::MAX)));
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
