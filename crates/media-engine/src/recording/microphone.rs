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
    let feed = maker.feed(config.sample_rate, config.channels);
    let gauge = maker.gauge.clone();
    device
        .build_input_stream(
            config,
            heard(feed),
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

/// Вызов звуковой карты с куском звука. Карта называет, когда этот кусок прозвучал и когда она зовёт программу: разница и
/// есть задержка микрофона. На столько раньше нынешнего мига стоит первый отсчёт куска — иначе весь дубль лёг бы на монтаж
/// позже картинки.
pub(super) fn heard<T>(
    mut feed: Feed,
) -> impl FnMut(&[T], &cpal::InputCallbackInfo) + Send + 'static
where
    T: SizedSample,
    f32: FromSample<T>,
{
    move |input, info| {
        let timestamp = info.timestamp();
        let age = timestamp.callback.duration_since(timestamp.capture);
        let now = Instant::now();
        feed.accept(input, now.checked_sub(age).unwrap_or(now));
    }
}
