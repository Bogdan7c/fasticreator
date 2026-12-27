//! Звуковая карта: как её открыть, какие её ошибки означают конец и как передать ей звук.
use super::{
    BUFFER_SECONDS, CHANNELS, FLUSH_TIMEOUT, Loss,
    callback::{Callback, CardControl},
    dial::Dial,
    pulse::Pulse,
    speakers::Speakers,
};
use crate::{
    error::{EngineError, Result},
    timeline::AudioFormat,
};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::{Producer, RingBuffer};
use std::{
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

/// Что карта выбрала сама.
#[derive(Clone, Copy, Debug)]
pub(super) struct CardShape {
    pub(super) sample_rate: u32,
    pub(super) channels: usize,
}

/// Что карта вызывает из своего потока.
pub(super) struct CardCalls {
    pub(super) sound: Callback,
    pub(super) errors: ErrorDesk,
}

/// Кто открывает карту. Настоящую — система, в проверках — подставная.
pub(super) trait CardHost {
    /// Открытая карта: звук идёт, пока она жива.
    type Stream;

    /// `preferred_rate` — частота монтажа: карта, которая её умеет, обходится без лишней
    /// передискретизации. `wire` узнаёт выбор карты и отвечает, что ей вызывать.
    fn open(
        &self,
        preferred_rate: u32,
        wire: impl FnOnce(CardShape) -> CardCalls,
    ) -> Result<Self::Stream>;
}

/// Карта, выбранная в системе.
pub(super) struct SystemCard;

impl CardHost for SystemCard {
    type Stream = cpal::Stream;

    fn open(
        &self,
        preferred_rate: u32,
        wire: impl FnOnce(CardShape) -> CardCalls,
    ) -> Result<cpal::Stream> {
        let failure = |error: cpal::Error| EngineError::AudioDevice(error.to_string());
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| EngineError::AudioDevice("не найдено".into()))?;
        let default = device.default_output_config().map_err(failure)?;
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
        let CardCalls { mut sound, errors } = wire(CardShape {
            sample_rate,
            channels: usize::from(default.channels()),
        });
        let stream = device
            .build_output_stream(
                config,
                move |output: &mut [f32], info: &cpal::OutputCallbackInfo| {
                    let timestamp = info.timestamp();
                    let latency = timestamp.playback.duration_since(timestamp.callback);
                    sound.fill(output, latency);
                },
                move |error| errors.accept(&error),
                None, // timeout: ждать открытия сколько нужно
            )
            .map_err(failure)?;
        stream.play().map_err(failure)?;
        Ok(stream)
    }
}

/// Разбирает ошибки карты: одни считает, после других карту надо открыть заново.
pub(super) struct ErrorDesk {
    dial: Arc<Dial>,
    failure: Arc<OnceLock<String>>,
}

impl ErrorDesk {
    pub(super) fn accept(&self, error: &cpal::Error) {
        match error.kind() {
            cpal::ErrorKind::Xrun => self.dial.count_xrun(),
            // Звук уже идёт на другом устройстве, открывать заново нечего.
            cpal::ErrorKind::DeviceChanged => self.dial.count_reroute(),
            cpal::ErrorKind::RealtimeDenied => self.dial.note_realtime_denied(),
            // Первая причина и есть настоящая: дальше карта повторяет её или жалуется на следствия.
            _ => {
                self.failure.get_or_init(|| error.to_string());
            }
        }
    }
}

/// Открытая карта вместе с буфером, из которого она берёт звук.
pub(super) struct Device<S> {
    /// Звук идёт, пока поток жив.
    _stream: S,
    pub(super) control: Arc<CardControl>,
    pub(super) producer: Producer<f32>,
    pub(super) format: AudioFormat,
    failure: Arc<OnceLock<String>>,
    pulse: Pulse,
}

impl<S> Device<S> {
    pub(super) fn open(
        host: &impl CardHost<Stream = S>,
        preferred_rate: u32,
        speakers: &Speakers,
    ) -> Result<Self> {
        let control = Arc::new(CardControl::new());
        let failure = Arc::new(OnceLock::new());
        let mut wired = None;
        let stream = host.open(preferred_rate, |shape| {
            let capacity = (f64::from(shape.sample_rate) * BUFFER_SECONDS) as usize * CHANNELS;
            let (producer, consumer) = RingBuffer::new(capacity);
            wired = Some((producer, shape.sample_rate));
            CardCalls {
                sound: Callback::new(
                    control.clone(),
                    consumer,
                    speakers.dial(),
                    shape.sample_rate,
                    shape.channels,
                ),
                errors: ErrorDesk {
                    dial: speakers.dial(),
                    failure: failure.clone(),
                },
            }
        })?;
        let (producer, sample_rate) =
            wired.ok_or_else(|| EngineError::AudioDevice("карта не взяла звук".into()))?;
        Ok(Self {
            _stream: stream,
            control,
            producer,
            format: AudioFormat {
                sample_rate,
                channels: CHANNELS as u16,
            },
            failure,
            pulse: Pulse::new(Instant::now()),
        })
    }

    /// Почему карта больше не играет: сказала сама или молча перестала звать. Спрашивать надо
    /// всё время, пока идёт игра, иначе молчания не заметить.
    pub(super) fn failure(&mut self, now: Instant) -> Option<Loss> {
        if let Some(reason) = self.failure.get() {
            return Some(Loss::Card(reason.clone()));
        }
        let has_stopped = self.pulse.has_stopped(self.control.calls(), now);
        has_stopped.then_some(Loss::NoAnswer)
    }

    /// Велит карте забыть старый звук и дожидается подтверждения.
    pub(super) fn flush(&mut self) -> bool {
        let generation = self.control.forget_sound();
        let deadline = Instant::now() + FLUSH_TIMEOUT;
        while !self.control.has_forgotten(generation) {
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }
}
