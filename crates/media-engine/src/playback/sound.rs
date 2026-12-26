//! Поток звука: микшер наполняет буфер, звуковая карта забирает из него сама.
use super::{
    Player, Shared,
    session::{PlaybackPhase, SoundReadiness},
    soundtrack::{self, Soundtrack},
};
use crate::{
    audio::{CardReport, PlayedRun},
    error::Result,
    time::MediaTime,
    timeline::Timeline,
};
use card::{CardHost, Device, SystemCard};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

mod callback;
mod card;
mod speakers;
#[cfg(test)]
mod tests;

pub(super) use speakers::Speakers;

/// Буфер на треть секунды: правка монтажа слышна почти сразу, а заминка диска — нет.
const BUFFER_SECONDS: f64 = 0.3;
/// Сколько звука накопить до старта.
const PREFILL_SECONDS: f64 = 0.08;
/// Кусок, который микшер готовит за раз, в отсчётах.
pub(super) const BLOCK_FRAMES: usize = 512;
pub(super) const CHANNELS: usize = 2;
/// Как часто досыпать буфер.
const REFILL_INTERVAL: Duration = Duration::from_millis(10);
/// Сколько ждать, пока карта заметит новый запуск.
const FLUSH_TIMEOUT: Duration = Duration::from_millis(300);
/// Причина, которую видит человек, когда поток звуковой карты молчит.
const NO_ANSWER: &str = "карта не отвечает";

impl Player {
    /// Как звук доходит до карты: пропуски и отсчёт, до которого она дошла. Ничего не забирает:
    /// спрашивать может сколько угодно слушателей.
    pub fn card_report(&self) -> CardReport {
        self.speakers.report()
    }
}

/// Тело потока звука.
pub(super) fn run(shared: &Shared, speakers: Arc<Speakers>) {
    run_on(&SystemCard, shared, &speakers);
}

fn run_on(host: &impl CardHost, shared: &Shared, speakers: &Speakers) {
    let mut room = SoundRoom::new(host, shared, speakers);
    while let Some(order) = room.next_order() {
        room.fulfil(&order);
    }
}

/// Что играть прямо сейчас.
struct Order {
    timeline: Arc<Timeline>,
    position: MediaTime,
    /// Номер запуска: новый велит начать с `position`.
    start: u64,
    content: u64,
    rate: f64,
}

impl Order {
    fn is_audible(&self) -> bool {
        soundtrack::is_audible(self.rate)
    }
}

/// Всё, чем владеет поток звука.
struct SoundRoom<'a, H: CardHost> {
    host: &'a H,
    shared: &'a Shared,
    speakers: &'a Speakers,
    soundtrack: Soundtrack,
    device: Option<Device<H::Stream>>,
    /// Номер запуска, для которого всё готово.
    ready_start: u64,
    content: u64,
    block: Vec<f32>,
}

impl<'a, H: CardHost> SoundRoom<'a, H> {
    fn new(host: &'a H, shared: &'a Shared, speakers: &'a Speakers) -> Self {
        let timeline = shared.lock().timeline.clone();
        Self {
            host,
            shared,
            speakers,
            soundtrack: Soundtrack::new(timeline),
            device: None,
            ready_start: 0,
            content: 0,
            block: vec![0.0; BLOCK_FRAMES * CHANNELS],
        }
    }

    /// Ждёт, пока игра не понадобится. `None` — проигрыватель закрывают.
    fn next_order(&self) -> Option<Order> {
        let mut session = self.shared.lock();
        loop {
            if session.shutdown {
                return None;
            }
            session.settle(Instant::now());
            let phase = session.phase();
            let rate = session.rate();
            if let Some(device) = &self.device {
                // На неслышной скорости буфер пуст нарочно, и карте брать из него нечего.
                let is_heard = phase == PlaybackPhase::Playing && soundtrack::is_audible(rate);
                device.control.set_playing(is_heard);
            }
            if matches!(phase, PlaybackPhase::Buffering | PlaybackPhase::Playing) {
                return Some(Order {
                    timeline: session.timeline.clone(),
                    position: session.position(Instant::now()),
                    start: session.start_number(),
                    content: session.content_number(),
                    rate,
                });
            }
            session = self.shared.wait(session, None);
        }
    }

    fn fulfil(&mut self, order: &Order) {
        if self.content != order.content {
            self.content = order.content;
            self.soundtrack.retry_broken();
        }
        self.soundtrack.show(&order.timeline);
        if self.ready_start != order.start {
            self.ready_start = order.start;
            self.prepare(order);
        }
        if order.is_audible()
            && let Err(error) = self.refill(order.start)
        {
            // Без звука монтаж играть можно, а вот часы карты без отсчётов встали бы навсегда.
            self.lose_device(error.to_string());
            let mut session = self.shared.lock();
            session.continue_silently(order.start, Instant::now());
            drop(session);
            self.shared.notify();
        }
        let session = self.shared.lock();
        if session.start_number() == order.start && !session.shutdown {
            drop(self.shared.wait(session, Some(REFILL_INTERVAL)));
        }
    }

    /// Готовит карту и сведение к новому запуску.
    fn prepare(&mut self, order: &Order) {
        if order.is_audible() {
            self.take_working_device(order.timeline.audio.sample_rate);
            if let Err(reason) = self.begin(order) {
                self.lose_device(reason);
            }
        } else if let Some(device) = &mut self.device
            && !device.flush()
        {
            // Иначе карта доиграла бы остаток звука, который был до разгона.
            self.lose_device(NO_ANSWER.into());
        }
        if self.device.is_none() || !order.is_audible() {
            let mut session = self.shared.lock();
            session.sound_ready(order.start, SoundReadiness::Silent, Instant::now());
            drop(session);
            self.shared.notify();
        }
    }

    /// Прежняя карта годится, пока она не сломалась; иначе открываем заново.
    fn take_working_device(&mut self, preferred_rate: u32) {
        let works = |device: &Device<H::Stream>| device.failure().is_none();
        if self.device.as_ref().is_some_and(works) {
            return;
        }
        // Прежний поток карты закрывается раньше, чем откроется новый.
        self.device = None;
        match Device::open(self.host, preferred_rate, self.speakers) {
            Ok(device) => {
                self.device = Some(device);
                self.report_device(None);
            }
            Err(error) => self.report_device(Some(error.to_string())),
        }
    }

    /// Ставит карту и сведение на начало запуска. Ошибка — причина для человека.
    fn begin(&mut self, order: &Order) -> std::result::Result<(), String> {
        let Some(device) = &mut self.device else {
            return Ok(());
        };
        if !device.flush() {
            return Err(NO_ANSWER.into());
        }
        let sample_rate = device.format.sample_rate;
        let run = PlayedRun {
            start: order.start,
            first_frame: order.position.to_samples(sample_rate),
            sample_rate,
            rate: order.rate,
            frames: 0,
        };
        self.speakers.begin_run(run, device.control.clone());
        self.soundtrack
            .start(device.format, order.position, order.rate)
            .map_err(|error| error.to_string())
    }

    /// Досыпает буфер карты доверху.
    fn refill(&mut self, start: u64) -> Result<()> {
        let Some(device) = &mut self.device else {
            return Ok(());
        };
        let sample_rate = f64::from(device.format.sample_rate);
        let capacity = device.producer.buffer().capacity();
        while device.producer.slots() >= self.block.len() {
            self.soundtrack.read(&mut self.block)?;
            // Место проверено условием цикла, а писатель у буфера один.
            for sample in &self.block {
                let _ = device.producer.push(*sample);
            }
            let filled = capacity - device.producer.slots();
            let prefilled = filled as f64 / CHANNELS as f64 >= sample_rate * PREFILL_SECONDS;
            let mut session = self.shared.lock();
            session.sound_issues.extend(self.soundtrack.take_issues());
            for (heard_at, levels) in self.soundtrack.take_levels() {
                session.record_levels(start, heard_at, levels);
            }
            if session.shutdown || session.start_number() != start {
                break;
            }
            if prefilled && session.phase() == PlaybackPhase::Buffering {
                let ready = SoundReadiness::Device(device.control.clock.clone());
                session.sound_ready(start, ready, Instant::now());
                let playing = session.phase() == PlaybackPhase::Playing;
                device.control.set_playing(playing);
                self.shared.notify();
            }
        }
        Ok(())
    }

    fn lose_device(&mut self, reason: String) {
        self.report_device(Some(reason));
        self.speakers.end_run();
        self.device = None;
    }

    fn report_device(&self, error: Option<String>) {
        self.shared.lock().device_error = error;
    }
}
