//! Сборка того, что приложению даёт движок: проигрыватель, разбор файлов и показ картинок.
use super::presentation::PictureLoader;
use crate::{
    config::AppConfig,
    engine::{
        playback::{EnginePlayback, PlaybackDevice},
        provider::{EngineMediaProvider, ProviderSettings},
        recorder::{SystemMicrophone, VoiceInput},
        voice_cleaning::{GpuVoiceCleaning, VoiceCleaning},
    },
    export::{ExportRunner, HelperProcess},
    gpu_textures::GpuSession,
    media::provider::MediaProvider,
    model::time::Time,
};
use anyhow::{Context, Result};

pub(super) struct EngineServices {
    pub(super) playback: Box<dyn PlaybackDevice>,
    pub(super) media: Box<dyn MediaProvider>,
    pub(super) pictures: PictureLoader,
    pub(super) exports: Box<dyn ExportRunner>,
    pub(super) microphone: Box<dyn VoiceInput>,
    pub(super) voices: Box<dyn VoiceCleaning>,
    #[cfg(test)]
    pub(super) fake_playback: Option<crate::engine::fake::FakePlayback>,
    #[cfg(test)]
    pub(super) fake_exports: crate::export::fake::FakeRunner,
    #[cfg(test)]
    pub(super) fake_microphone: crate::engine::recorder::fake::FakeMicrophone,
    #[cfg(test)]
    pub(super) fake_voices: crate::engine::voice_cleaning::fake::FakeVoiceCleaning,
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
        let media = EngineMediaProvider::new(gpu.gpu.clone(), gpu.wake.clone(), settings)
            .context("Не удалось запустить потоки разбора файлов")?;
        let exports = HelperProcess::new(gpu.wake.clone());
        let microphone = SystemMicrophone::new(gpu.wake.clone());
        let wake = gpu.wake.clone();
        let limit = config.media.clean_voice_limit;
        let voices = GpuVoiceCleaning::new(gpu.gpu.clone(), limit, move || wake())
            .context("Не удалось запустить потоки нейросетей")?;
        let playback = EnginePlayback::new(gpu.gpu, gpu.wake)
            .context("Не удалось запустить потоки воспроизведения")?;
        Ok(Self {
            playback: Box::new(playback),
            media: Box::new(media),
            pictures: PictureLoader::new(gpu.textures),
            exports: Box::new(exports),
            microphone: Box::new(microphone),
            voices: Box::new(voices),
            #[cfg(test)]
            fake_playback: None,
            #[cfg(test)]
            fake_exports: Default::default(),
            #[cfg(test)]
            fake_microphone: Default::default(),
            #[cfg(test)]
            fake_voices: Default::default(),
        })
    }

    /// Управляемые исполнители: интерфейс проверяется без видеокарты и без ожиданий.
    #[cfg(test)]
    pub(super) fn for_tests() -> Self {
        let playback = crate::engine::fake::FakePlayback::new();
        let exports = crate::export::fake::FakeRunner::default();
        let microphone = crate::engine::recorder::fake::FakeMicrophone::default();
        let voices = crate::engine::voice_cleaning::fake::FakeVoiceCleaning::default();
        Self {
            playback: Box::new(playback.clone()),
            media: Box::new(crate::media::MockMediaProvider::new(
                crate::media::MockScenario::default(),
            )),
            pictures: PictureLoader::default(),
            exports: Box::new(exports.clone()),
            microphone: Box::new(microphone.clone()),
            voices: Box::new(voices.clone()),
            fake_playback: Some(playback),
            fake_exports: exports,
            fake_microphone: microphone,
            fake_voices: voices,
        }
    }
}
