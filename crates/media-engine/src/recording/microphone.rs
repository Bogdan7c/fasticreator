//! Системный микрофон.
use super::{feed::Feed, intake::FeedMaker};
use crate::error::{EngineError, Result};
use cpal::{
    FromSample, SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::time::Instant;

fn failure(error: cpal::Error) -> EngineError {
    EngineError::Microphone(error.to_string())
}

/// Включает микрофон, выбранный в системе. Звук идёт, пока жив ответ.
pub(super) fn open(maker: FeedMaker) -> Result<(cpal::Stream, u32)> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or_else(|| EngineError::Microphone("не найден".into()))?;
    let config = device.default_input_config().map_err(failure)?;
    let stream = match config.sample_format() {
        SampleFormat::F32 => listen::<f32>(&device, config.config(), &maker),
        SampleFormat::I32 => listen::<i32>(&device, config.config(), &maker),
        SampleFormat::I24 => listen::<cpal::I24>(&device, config.config(), &maker),
        SampleFormat::I16 => listen::<i16>(&device, config.config(), &maker),
        other => Err(EngineError::Microphone(format!(
            "неизвестный вид звука {other}"
        ))),
    }?;
    maker.may_listen()?;
    stream.play().map_err(failure)?;
    Ok((stream, config.sample_rate()))
}

fn listen<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    maker: &FeedMaker,
) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let mut feed: Feed = maker.feed(config.sample_rate, config.channels);
    let gauge = maker.gauge.clone();
    device
        .build_input_stream(
            config,
            move |input: &[T], info: &cpal::InputCallbackInfo| {
                let timestamp = info.timestamp();
                let age = timestamp.callback.duration_since(timestamp.capture);
                let now = Instant::now();
                feed.accept(input, now.checked_sub(age).unwrap_or(now));
            },
            move |error| match error.kind() {
                // Карта продолжит сама, а пропавшее место займёт тишина.
                cpal::ErrorKind::Xrun => gauge.note_skip(),
                // Запись работает и без повышенного приоритета потока.
                cpal::ErrorKind::RealtimeDenied => {}
                _ => gauge.note_failure(failure(error)),
            },
            None, // timeout: ждать открытия сколько нужно
        )
        .map_err(failure)
}
