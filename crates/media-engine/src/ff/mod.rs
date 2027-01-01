//! Тонкие безопасные обёртки над теми частями FFmpeg, которых нет в `ffmpeg-next`.
//! Весь `unsafe` движка собран в этом каталоге и в `decode`.
pub(crate) mod graph;
pub(crate) mod hardware;
pub(crate) mod shader_codecs;
pub(crate) mod stream_header;
pub(crate) mod video_block;

use std::sync::OnceLock;

/// Включает FFmpeg один раз за процесс. Его журнал оставляем только для настоящих ошибок.
pub(crate) fn ensure_initialized() -> crate::error::Result<()> {
    static STATE: OnceLock<Result<(), String>> = OnceLock::new();
    STATE
        .get_or_init(|| {
            ffmpeg_next::init().map_err(|error| error.to_string())?;
            ffmpeg_next::log::set_level(ffmpeg_next::log::Level::Fatal);
            Ok(())
        })
        .clone()
        .map_err(|reason| crate::error::EngineError::filter("ffmpeg", reason))
}
