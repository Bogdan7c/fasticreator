//! Часть записи, которая живёт внутри вызова звуковой карты: не ждёт и не выделяет память.
//!
//! Счёт идёт в отсчётах с первого принятого куска, и ведёт его сам вызов карты ([`Gauge::heard`]): принятое — уже сказанное, где бы оно ни лежало и ответила ли система об устройстве. Чего не довезли, о том говорит дыра с точным местом и точной длиной, поэтому сказанное после неё стоит там же, где стояло бы без
//! неё.
use crate::error::EngineError;
use cpal::{FromSample, Sample};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Сколько звука помещается между вызовом карты и потоком, который его забирает. Не настройка: поток этот ничего не ждёт и приходит каждую сотую секунды, а запас на медленный диск
/// лежит за ним, в [`Stock`](super::stock::Stock).
const QUEUE_SECONDS: usize = 4;
/// Сколько дыр помещается там же. Кончится место — дыра растёт, пока о ней не скажут.
const QUEUE_GAPS: usize = 256;

/// Отметка в счёте принятого: дальше не принимают.
const IS_CLOSED: u64 = 1 << 63;

/// Что вызов карты сообщает потоку записи.
#[derive(Debug, Default)]
pub(super) struct Gauge {
    /// Сколько отсчётов прозвучало с первого принятого, вместе с потерянными. Старший бит — [`IS_CLOSED`]: счёт и конец приёма меняют одним движением, и о каждом отсчёте известно, приняли его или нет.
    heard: AtomicU64,
    sample_rate: OnceLock<u32>,
    /// Начало записи по первому ответу карты.
    first_answer: OnceLock<Instant>,
    /// На сколько наносекунд раньше оно было на самом деле.
    earlier_by: AtomicU64,
    /// Карта потеряла кусок звука: сколько именно, покажет время следующего куска.
    skipped: AtomicBool,
    /// Сколько отсчётов не довезли за всю запись.
    lost: AtomicU64,
    /// Когда перестали принимать.
    closing: OnceLock<Instant>,
    failure: OnceLock<EngineError>,
}

impl Gauge {
    /// Принимает ли запись ещё столько отсчётов. Приняла — они сказаны, и с этого мига их берегут.
    fn admits(&self, samples: u64) -> bool {
        let admitted = self
            .heard
            .try_update(Ordering::AcqRel, Ordering::Acquire, |own| {
                (own & IS_CLOSED == 0).then(|| own + samples)
            });
        admitted.is_ok()
    }

    /// Дальше не принимают ничего. Отвечает, сколько приняли: всё это уже в очереди или ляжет в неё сейчас же.
    pub(super) fn closes(&self) -> u64 {
        let _ = self.closing.set(Instant::now());
        self.heard.fetch_or(IS_CLOSED, Ordering::AcqRel) & !IS_CLOSED
    }

    /// Сколько отсчётов прозвучало с первого принятого. Карта могла потерять и самый последний кусок: сколько в нём было, добавится, когда источник закроют.
    pub(super) fn heard(&self) -> u64 {
        self.heard.load(Ordering::Acquire) & !IS_CLOSED
    }

    pub(super) fn sample_rate(&self) -> Option<u32> {
        self.sample_rate.get().copied()
    }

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

    pub(super) fn lost(&self) -> u64 {
        self.lost.load(Ordering::Acquire)
    }
}

/// Дыра: столько отсчётов пропало сразу за отсчётом номер `at` из тех, что довезли.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Gap {
    pub at: u64,
    pub length: u64,
}

/// Что вызов карты передаёт дальше.
pub(super) struct Heard {
    pub sound: Consumer<f32>,
    pub gaps: Consumer<Gap>,
}

/// Сводит звук карты в один канал и складывает в очередь. Голос — это один источник, а у многих
/// карт микрофон слышен только слева: в стерео он и на монтаже звучал бы в одно ухо.
pub(super) struct Feed {
    sound: Producer<f32>,
    gaps: Producer<Gap>,
    gauge: Arc<Gauge>,
    sample_rate: u32,
    channels: usize,
    /// Сколько отсчётов уже в очереди.
    sent: u64,
    /// Дыра, о которой ещё не сказано.
    gap: u64,
    /// Сколько отсчётов уже пришло, пока начало записи ещё уточняется.
    settling: Option<u32>,
    /// Когда должен прозвучать следующий отсчёт.
    expected: Option<Instant>,
}

impl Feed {
    pub(super) fn new(gauge: Arc<Gauge>, sample_rate: u32, channels: u16) -> (Self, Heard) {
        let room = sample_rate as usize * QUEUE_SECONDS;
        Self::with_room(room, gauge, sample_rate, channels)
    }

    pub(super) fn with_room(
        room: usize,
        gauge: Arc<Gauge>,
        sample_rate: u32,
        channels: u16,
    ) -> (Self, Heard) {
        let _ = gauge.sample_rate.set(sample_rate);
        let (sound, heard_sound) = RingBuffer::new(room);
        let (gaps, heard_gaps) = RingBuffer::new(QUEUE_GAPS);
        let feed = Self {
            sound,
            gaps,
            gauge,
            sample_rate,
            channels: usize::from(channels.max(1)),
            sent: 0,
            gap: 0,
            settling: Some(0),
            expected: None,
        };
        let heard = Heard {
            sound: heard_sound,
            gaps: heard_gaps,
        };
        (feed, heard)
    }

    /// Сколько ещё поместится. Настоящей карте это не нужно: за её куском стоит настоящее время, а подставная говорит быстрее любого человека.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn room(&self) -> usize {
        self.sound.slots()
    }

    /// Дальше не принимают: сказанное после этого никому не обещано.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn is_heard_out(&self) -> bool {
        self.gauge.closing.get().is_some()
    }

    /// Принимает кусок, первый отсчёт которого прозвучал в `captured`. `false` — запись уже не слушает.
    pub(super) fn accept<T>(&mut self, input: &[T], captured: Instant) -> bool
    where
        T: Sample,
        f32: FromSample<T>,
    {
        let frames = input.len() / self.channels;
        if frames == 0 {
            return true;
        }
        // До первого куска терять было нечего: счёт начинается с него, и начало записи даёт он же.
        let is_after_skip = self.gauge.skipped.swap(false, Ordering::AcqRel);
        // Без замены пропуска весь звук после него уехал бы раньше картинки.
        let skipped = self.expected.filter(|_| is_after_skip);
        let skipped = skipped.map_or(0, |expected| self.samples_between(expected, captured));
        if !self.gauge.admits(frames as u64 + skipped) {
            return false;
        }
        self.settle(frames, captured, is_after_skip);
        self.lose(skipped);
        let length = Duration::from_secs_f64(frames as f64 / f64::from(self.sample_rate));
        self.expected = Some(captured + length);
        for frame in input.chunks_exact(self.channels) {
            if !self.send(mono(frame)) {
                self.lose(1);
            }
        }
        true
    }

    /// `false` — очередь полна. Сперва говорят о дыре, и только потом кладут звук, который за ней.
    fn send(&mut self, sample: f32) -> bool {
        if self.sound.is_full() {
            return false;
        }
        if self.gap > 0 {
            let gap = Gap {
                at: self.sent,
                length: self.gap,
            };
            if self.gaps.push(gap).is_err() {
                return false;
            }
            self.gap = 0;
        }
        let is_sent = self.sound.push(sample).is_ok();
        self.sent += u64::from(is_sent);
        is_sent
    }

    fn lose(&mut self, samples: u64) {
        self.gap += samples;
        self.gauge.lost.fetch_add(samples, Ordering::AcqRel);
    }

    fn samples_between(&self, from: Instant, to: Instant) -> u64 {
        let passed = to.saturating_duration_since(from).as_secs_f64();
        (passed * f64::from(self.sample_rate)).round() as u64
    }

    /// Уточняет начало записи по кускам первой секунды. Дальше нельзя: часы карты и компьютера
    /// понемногу расходятся, и за час набежала бы заметная разница.
    fn settle(&mut self, frames: usize, captured: Instant, is_after_skip: bool) {
        let Some(known) = self.settling else {
            return;
        };
        // После потерянного куска счёт отсчётов уже не говорит о времени.
        if known >= self.sample_rate || (known > 0 && is_after_skip) {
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

/// Источник закрыли: больше звука не будет, а о последней дыре сказать уже нечем, кроме общего счёта.
impl Drop for Feed {
    fn drop(&mut self) {
        let is_after_skip = self.gauge.skipped.swap(false, Ordering::AcqRel);
        if is_after_skip && let Some(expected) = self.expected {
            let closed = self.gauge.closing.get().copied();
            let closed = closed.unwrap_or_else(Instant::now);
            let skipped = self.samples_between(expected, closed);
            self.lose(skipped);
            self.gauge.heard.fetch_add(skipped, Ordering::AcqRel);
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
