//! То, что карта вызывает из своего потока. Опоздать здесь нельзя: ни ждать, ни выделять память,
//! ни освобождать её. За этим следит сторож в тестах.
use super::{CHANNELS, speakers::Dial};
use crate::playback::clock::AudioClock;
use rtrb::Consumer;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Общее между нашим потоком и потоком карты. Только атомики: карте ждать нельзя.
pub(super) struct CardControl {
    playing: AtomicBool,
    /// Номер поколения: новый велит карте выбросить старый звук.
    generation: AtomicU64,
    acknowledged: AtomicU64,
    progress: Progress,
    pub(super) clock: Arc<AudioClock>,
}

impl CardControl {
    pub(super) fn new() -> Self {
        Self {
            playing: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            acknowledged: AtomicU64::new(0),
            progress: Progress(AtomicU64::new(0)),
            clock: Arc::new(AudioClock::new()),
        }
    }

    pub(super) fn set_playing(&self, playing: bool) {
        self.playing.store(playing, Ordering::Release);
    }

    /// Велит карте замолчать и забыть старый звук. Отвечает номером нового поколения.
    pub(super) fn forget_sound(&self) -> u64 {
        self.set_playing(false);
        self.generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Выбросила ли карта всё, что было до поколения `generation`.
    pub(super) fn has_forgotten(&self, generation: u64) -> bool {
        self.acknowledged.load(Ordering::Acquire) == generation
    }

    /// Сколько отсчётов поколения `generation` карта забрала. `None` — она занята другим.
    pub(super) fn frames_of(&self, generation: u64) -> Option<u64> {
        self.progress.of(generation)
    }
}

/// Поколение и число сыгранных отсчётов одним числом: прочитать их врозь значило бы иногда
/// приписать новому запуску отсчёты старого.
struct Progress(AtomicU64);

impl Progress {
    /// Отсчётов столько не бывает и за десять лет, а поколениям хватает и младших разрядов:
    /// спрашивают только о соседних.
    const FRAME_BITS: u32 = 48;
    const FRAMES: u64 = (1 << Self::FRAME_BITS) - 1;

    fn store(&self, generation: u64, frames: u64) {
        let packed = (generation << Self::FRAME_BITS) | (frames & Self::FRAMES);
        self.0.store(packed, Ordering::Release);
    }

    fn of(&self, generation: u64) -> Option<u64> {
        let packed = self.0.load(Ordering::Acquire);
        let is_same =
            packed >> Self::FRAME_BITS == (generation << Self::FRAME_BITS) >> Self::FRAME_BITS;
        is_same.then_some(packed & Self::FRAMES)
    }
}

/// Часть, которая живёт внутри вызова звуковой карты.
pub(super) struct Callback {
    pub(super) control: Arc<CardControl>,
    pub(super) consumer: Consumer<f32>,
    pub(super) dial: Arc<Dial>,
    generation: u64,
    played: u64,
    sample_rate: u32,
    device_channels: usize,
}

impl Callback {
    pub(super) fn new(
        control: Arc<CardControl>,
        consumer: Consumer<f32>,
        dial: Arc<Dial>,
        sample_rate: u32,
        device_channels: usize,
    ) -> Self {
        Self {
            generation: control.generation(),
            control,
            consumer,
            dial,
            played: 0,
            sample_rate,
            device_channels: device_channels.max(1),
        }
    }

    /// Заполняет буфер карты; звук прозвучит через `latency`.
    pub(super) fn fill(&mut self, output: &mut [f32], latency: Duration) {
        output.fill(0.0);
        self.follow_generation();
        if !self.control.playing.load(Ordering::Acquire) {
            return;
        }
        let wanted = output.len() / self.device_channels;
        let frames = wanted.min(self.consumer.slots() / CHANNELS);
        if frames < wanted {
            self.dial.count_shortage(wanted - frames);
        }
        if frames > 0 {
            let played = self.played as f64 / f64::from(self.sample_rate);
            let played = Duration::from_secs_f64(played);
            self.control.clock.report(played, Instant::now(), latency);
        }
        for target in output.chunks_exact_mut(self.device_channels).take(frames) {
            self.give(target);
        }
        if self.dial.is_muted() {
            output.fill(0.0);
        }
        self.played += frames as u64;
        self.control.progress.store(self.generation, self.played);
    }

    /// Выбрасывает старый звук, если велели начать новое поколение.
    fn follow_generation(&mut self) {
        let generation = self.control.generation();
        if generation == self.generation {
            return;
        }
        let stale = self.consumer.slots();
        if let Ok(chunk) = self.consumer.read_chunk(stale) {
            chunk.commit_all();
        }
        self.generation = generation;
        self.played = 0;
        self.control.clock.reset();
        self.control.progress.store(generation, 0);
        self.control
            .acknowledged
            .store(generation, Ordering::Release);
    }

    /// Раздаёт один отсчёт по каналам карты.
    fn give(&mut self, target: &mut [f32]) {
        for channel in 0..CHANNELS {
            let sample = self.consumer.pop().unwrap_or(0.0);
            // У моноустройства второй канал идёт в тот же динамик.
            let speaker = channel.min(self.device_channels - 1);
            target[speaker] += if self.device_channels == 1 {
                sample * 0.5
            } else {
                sample
            };
        }
    }

    #[cfg(test)]
    pub(super) const fn played(&self) -> u64 {
        self.played
    }
}
