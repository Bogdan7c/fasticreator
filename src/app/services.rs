//! Сборка того, что приложению даёт движок: проигрыватель, разбор файлов и показ картинок.
use super::presentation::PictureLoader;
use crate::{
    config::AppConfig,
    engine::{
        playback::{EnginePlayback, PlaybackDevice},
        provider::{EngineMediaProvider, ProviderSettings},
    },
    gpu_textures::GpuSession,
    media::provider::MediaProvider,
    model::time::Time,
};
use anyhow::{Context, Result};

pub(super) struct EngineServices {
    pub(super) playback: Box<dyn PlaybackDevice>,
    pub(super) media: Box<dyn MediaProvider>,
    pub(super) pictures: PictureLoader,
    #[cfg(test)]
    pub(super) fake_playback: Option<crate::engine::fake::FakePlayback>,
}

impl EngineServices {
    /// Настоящий движок на видеокарте окна.
    pub(super) fn on_gpu(gpu: GpuSession, config: &AppConfig) -> Result<Self> {
        let settings = ProviderSettings {
            still_duration: Time::try_from_secs_f64(config.media.still_duration.as_secs_f64())
                .map_err(|error| {
                    anyhow::anyhow!("Недопустимая длительность картинки: {error:?}")
                })?,
        };
        let media = EngineMediaProvider::new(gpu.context.clone(), gpu.wake.clone(), settings)
            .context("Не удалось запустить потоки разбора файлов")?;
        let playback = EnginePlayback::new(gpu.context, gpu.wake)
            .context("Не удалось запустить потоки воспроизведения")?;
        Ok(Self {
            playback: Box::new(playback),
            media: Box::new(media),
            pictures: PictureLoader::new(gpu.textures),
            #[cfg(test)]
            fake_playback: None,
        })
    }

    /// Управляемые исполнители: интерфейс проверяется без видеокарты и без ожиданий.
    #[cfg(test)]
    pub(super) fn for_tests() -> Self {
        let playback = crate::engine::fake::FakePlayback::new();
        Self {
            playback: Box::new(playback.clone()),
            media: Box::new(crate::media::MockMediaProvider::new(
                crate::media::MockScenario::default(),
            )),
            pictures: PictureLoader::default(),
            fake_playback: Some(playback),
        }
    }
}
