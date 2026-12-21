//! Поток звука: микшер наполняет буфер, звуковая карта забирает из него сама.
use super::{
    Shared,
    clock::AudioClock,
    session::{PlaybackPhase, SoundReadiness},
};
use crate::{
    audio::AudioMixer,
    error::{EngineError, Result},
    time::MediaTime,
    timeline::AudioFormat,
};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Буфер на треть секунды: правка монтажа слышна почти сразу, а заминка диска — нет.
const BUFFER_SECONDS: f64 = 0.3;
/// Сколько звука накопить до старта.
const PREFILL_SECONDS: f64 = 0.08;
/// Кусок, который микшер готовит за раз, в отсчётах.
const BLOCK_FRAMES: usize = 512;
const CHANNELS: usize = 2;
/// Как часто досыпать буфер.
const REFILL_INTERVAL: Duration = Duration::from_millis(10);
/// Сколько ждать, пока карта заметит новый запуск.
const FLUSH_TIMEOUT: Duration = Duration::from_millis(300);

/// Общее между интерфейсом и вызовом карты: индикатор громкости и выключатель звука.
#[derive(Debug, Default)]
pub(super) struct Levels {
    /// Пиковая громкость последнего куска.
    peaks: [AtomicU32; CHANNELS],
    /// Не слышно, но индикатор и часы продолжают работать.
    muted: AtomicBool,
}

impl Levels {
    pub(super) fn read(&self) -> [f32; CHANNELS] {
        self.peaks
            .each_ref()
            .map(|level| f32::from_bits(level.load(Ordering::Relaxed)))
    }

    pub(super) fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    fn write(&self, peaks: [f32; CHANNELS]) {
        for (level, peak) in self.peaks.iter().zip(peaks) {
            level.store(peak.to_bits(), Ordering::Relaxed);
        }
    }
}

/// Общее между нашим потоком и потоком карты. Только атомики: карте ждать нельзя.
struct DeviceControl {
    playing: AtomicBool,
    /// Номер запуска: новый велит карте выбросить старый звук.
    generation: AtomicU64,
    acknowledged: AtomicU64,
    first_sample: AtomicU64,
    failed: AtomicBool,
    clock: Arc<AudioClock>,
}

struct Device {
    /// Звук идёт, пока поток жив.
    _stream: cpal::Stream,
    control: Arc<DeviceControl>,
    producer: Producer<f32>,
    format: AudioFormat,
}

/// Часть, которая живёт внутри вызова звуковой карты.
struct Callback {
    control: Arc<DeviceControl>,
    consumer: Consumer<f32>,
    generation: u64,
    played: u64,
    sample_rate: u32,
    device_channels: usize,
    levels: Arc<Levels>,
}

impl Callback {
    /// Заполняет буфер карты. Не выделяет память и не блокируется.
    fn fill(&mut self, output: &mut [f32], latency: Duration) {
        output.fill(0.0);
        let generation = self.control.generation.load(Ordering::Acquire);
        if generation != self.generation {
            let stale = self.consumer.slots();
            if let Ok(chunk) = self.consumer.read_chunk(stale) {
                chunk.commit_all();
            }
            self.generation = generation;
            self.played = 0;
            self.control.clock.reset();
            self.control
                .acknowledged
                .store(generation, Ordering::Release);
        }
        let mut peaks = [0f32; CHANNELS];
        if self.control.playing.load(Ordering::Acquire) {
            let wanted = output.len() / self.device_channels;
            let frames = wanted.min(self.consumer.slots() / CHANNELS);
            if frames > 0 {
                let first = self.control.first_sample.load(Ordering::Acquire) + self.played;
                let media = MediaTime::from_samples(first as i64, self.sample_rate);
                self.control.clock.report(media, Instant::now(), latency);
            }
            for target in output.chunks_exact_mut(self.device_channels).take(frames) {
                for (channel, peak) in peaks.iter_mut().enumerate() {
                    let sample = self.consumer.pop().unwrap_or(0.0);
                    *peak = peak.max(sample.abs());
                    // У моноустройства второй канал идёт в тот же динамик.
                    let speaker = channel.min(self.device_channels - 1);
                    target[speaker] += if self.device_channels == 1 {
                        sample * 0.5
                    } else {
                        sample
                    };
                }
            }
            if self.levels.muted.load(Ordering::Relaxed) {
                output.fill(0.0);
            }
            self.played += frames as u64;
        }
        self.levels.write(peaks);
    }
}

impl Device {
    fn open(preferred_rate: u32, levels: Arc<Levels>) -> Result<Self> {
        let failure = |error: cpal::Error| EngineError::AudioDevice(error.to_string());
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| EngineError::AudioDevice("не найдено".into()))?;
        let default = device.default_output_config().map_err(failure)?;
        // Берём частоту проекта, если карта её умеет: лишняя передискретизация ни к чему.
        let supports_preferred = device
            .supported_output_configs()
            .map_err(failure)?
            .any(|range| {
                range.sample_format() == cpal::SampleFormat::F32
                    && range.channels() == default.channels()
                    && (range.min_sample_rate()..=range.max_sample_rate()).contains(&preferred_rate)
            });
        let sample_rate = if supports_preferred {
            preferred_rate
        } else {
            default.sample_rate()
        };
        let config = cpal::StreamConfig {
            channels: default.channels(),
            sample_rate,
            buffer_size: cpal::BufferSize::Default,
        };
        let capacity = (f64::from(sample_rate) * BUFFER_SECONDS) as usize * CHANNELS;
        let (producer, consumer) = RingBuffer::new(capacity);
        let control = Arc::new(DeviceControl {
            playing: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            acknowledged: AtomicU64::new(0),
            first_sample: AtomicU64::new(0),
            failed: AtomicBool::new(false),
            clock: Arc::new(AudioClock::new()),
        });
        let mut callback = Callback {
            control: control.clone(),
            consumer,
            generation: 0,
            played: 0,
            sample_rate,
            device_channels: usize::from(default.channels()).max(1),
            levels,
        };
        let on_error = control.clone();
        let stream = device
            .build_output_stream(
                config,
                move |output: &mut [f32], info: &cpal::OutputCallbackInfo| {
                    let timestamp = info.timestamp();
                    callback.fill(
                        output,
                        timestamp.playback.duration_since(timestamp.callback),
                    );
                },
                move |error| {
                    // Короткий пропуск карта переживает сама; остальное требует открыть её заново.
                    if error.kind() != cpal::ErrorKind::Xrun {
                        on_error.failed.store(true, Ordering::Release);
                    }
                },
                None, // timeout: ждать открытия сколько нужно
            )
            .map_err(failure)?;
        stream.play().map_err(failure)?;
        Ok(Self {
            _stream: stream,
            control,
            producer,
            format: AudioFormat {
                sample_rate,
                channels: CHANNELS as u16,
            },
        })
    }

    /// Велит карте забыть старый звук и дожидается подтверждения.
    fn flush(&mut self, first_sample: i64) -> bool {
        self.control.playing.store(false, Ordering::Release);
        self.control
            .first_sample
            .store(first_sample.max(0) as u64, Ordering::Release);
        let generation = self.control.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let deadline = Instant::now() + FLUSH_TIMEOUT;
        while self.control.acknowledged.load(Ordering::Acquire) != generation {
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }
}

/// Тело потока звука.
pub(super) fn run(shared: &Shared, levels: Arc<Levels>) {
    let mut mixer = AudioMixer::new();
    let mut device: Option<Device> = None;
    let mut started = 0;
    let mut content = 0;
    let mut next_sample = 0i64;
    let mut block = vec![0f32; BLOCK_FRAMES * CHANNELS];
    loop {
        let mut session = shared.lock();
        if session.shutdown {
            return;
        }
        session.settle(Instant::now());
        let phase = session.phase();
        let running = matches!(phase, PlaybackPhase::Buffering | PlaybackPhase::Playing);
        if let Some(device) = &device {
            device
                .control
                .playing
                .store(phase == PlaybackPhase::Playing, Ordering::Release);
        }
        if !running {
            levels.write([0.0; CHANNELS]);
            drop(shared.wait(session, None));
            continue;
        }
        if content != session.content_number() {
            content = session.content_number();
            mixer.retry_broken();
        }
        let timeline = session.timeline.clone();
        let position = session.position(Instant::now());
        let start = session.start_number();
        let audible = session.rate() == 1.0;
        drop(session);

        if start != started {
            started = start;
            if audible {
                device = ready_device(shared, device.take(), timeline.audio.sample_rate, &levels);
                if let Some(open) = &mut device {
                    next_sample = position.to_samples(open.format.sample_rate);
                    if !open.flush(next_sample) {
                        report_device(shared, Some("карта не отвечает".into()));
                        device = None;
                    }
                }
            }
            if device.is_none() || !audible {
                shared
                    .lock()
                    .sound_ready(start, SoundReadiness::Silent, Instant::now());
                shared.notify();
            }
        }
        if let Some(open) = device.as_mut().filter(|_| audible) {
            let capacity = open.producer.buffer().capacity();
            while open.producer.slots() >= block.len() {
                let issues = mixer.mix(&timeline, open.format, next_sample, &mut block);
                next_sample += BLOCK_FRAMES as i64;
                // Место проверено условием цикла, а писатель у буфера один.
                for sample in &block {
                    let _ = open.producer.push(*sample);
                }
                let filled = capacity - open.producer.slots();
                let prefilled = filled as f64 / CHANNELS as f64
                    >= f64::from(open.format.sample_rate) * PREFILL_SECONDS;
                let mut session = shared.lock();
                session.sound_issues.extend(issues);
                if session.shutdown || session.start_number() != start {
                    break;
                }
                if prefilled && session.phase() == PlaybackPhase::Buffering {
                    let ready = SoundReadiness::Device(open.control.clock.clone());
                    session.sound_ready(start, ready, Instant::now());
                    let playing = session.phase() == PlaybackPhase::Playing;
                    open.control.playing.store(playing, Ordering::Release);
                    shared.notify();
                }
            }
        }
        let session = shared.lock();
        if session.start_number() == started && !session.shutdown {
            drop(shared.wait(session, Some(REFILL_INTERVAL)));
        }
    }
}

/// Рабочая карта: прежняя либо открытая заново после сбоя.
fn ready_device(
    shared: &Shared,
    current: Option<Device>,
    sample_rate: u32,
    levels: &Arc<Levels>,
) -> Option<Device> {
    if let Some(device) = current
        && !device.control.failed.load(Ordering::Acquire)
    {
        return Some(device);
    }
    match Device::open(sample_rate, levels.clone()) {
        Ok(device) => {
            report_device(shared, None);
            Some(device)
        }
        Err(error) => {
            report_device(shared, Some(error.to_string()));
            None
        }
    }
}

fn report_device(shared: &Shared, error: Option<String>) {
    shared.lock().device_error = error;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn callback(device_channels: usize) -> (Producer<f32>, Callback) {
        let (producer, consumer) = RingBuffer::new(64);
        let control = Arc::new(DeviceControl {
            playing: AtomicBool::new(true),
            generation: AtomicU64::new(0),
            acknowledged: AtomicU64::new(0),
            first_sample: AtomicU64::new(48_000),
            failed: AtomicBool::new(false),
            clock: Arc::new(AudioClock::new()),
        });
        let callback = Callback {
            control,
            consumer,
            generation: 0,
            played: 0,
            sample_rate: 48_000,
            device_channels,
            levels: Arc::default(),
        };
        (producer, callback)
    }

    #[test]
    fn card_gets_sound_then_silence_and_forgets_it_on_a_new_start() {
        let (mut producer, mut callback) = callback(2);
        for sample in [0.1, 0.2, 0.3, 0.4] {
            producer.push(sample).unwrap();
        }
        let mut output = [9.0; 6];
        callback.fill(&mut output, Duration::ZERO);
        assert_eq!(output, [0.1, 0.2, 0.3, 0.4, 0.0, 0.0]);
        assert_eq!(callback.levels.read(), [0.3, 0.4]);
        assert_eq!(callback.played, 2);

        producer.push(0.7).unwrap();
        producer.push(0.7).unwrap();
        callback.control.generation.store(1, Ordering::Release);
        callback.fill(&mut output, Duration::ZERO);
        assert_eq!(output, [0.0; 6]);
        assert_eq!(callback.control.acknowledged.load(Ordering::Acquire), 1);
    }

    #[test]
    fn muted_card_is_silent_but_time_and_meter_go_on() {
        let (mut producer, mut callback) = callback(2);
        callback.levels.set_muted(true);
        producer.push(0.5).unwrap();
        producer.push(0.6).unwrap();
        let mut output = [9.0; 2];
        callback.fill(&mut output, Duration::ZERO);
        assert_eq!(output, [0.0; 2]);
        assert_eq!(callback.levels.read(), [0.5, 0.6]);
        assert_eq!(callback.played, 1);
    }

    #[test]
    fn surround_and_mono_cards_get_both_channels() {
        let (mut producer, mut callback) = callback(4);
        producer.push(0.2).unwrap();
        producer.push(0.6).unwrap();
        let mut output = [0.0; 4];
        callback.fill(&mut output, Duration::ZERO);
        assert_eq!(output, [0.2, 0.6, 0.0, 0.0]);
        let (mut producer, mut callback) = self::callback(1);
        producer.push(0.2).unwrap();
        producer.push(0.6).unwrap();
        let mut output = [0.0; 1];
        callback.fill(&mut output, Duration::ZERO);
        assert!((output[0] - 0.4).abs() < 1e-6);
    }
}
