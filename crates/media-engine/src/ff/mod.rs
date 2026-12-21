//! Тонкие безопасные обёртки над теми частями FFmpeg, которых нет в `ffmpeg-next`.
//! Весь `unsafe` движка собран в этом каталоге и в `decode`.
pub(crate) mod graph;
pub(crate) mod hardware;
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

/// Вторая ссылка на те же данные кадра. `clone()` из `ffmpeg-next` копирует пиксели
/// и для кадра в видеопамяти даёт пустышку, поэтому в движке он не используется.
pub(crate) fn share_frame(
    frame: &ffmpeg_next::frame::Video,
) -> crate::error::Result<ffmpeg_next::frame::Video> {
    let mut shared = ffmpeg_next::frame::Video::empty();
    // SAFETY: новый кадр пуст, исходный жив; FFmpeg увеличивает счётчики ссылок.
    let status = unsafe { ffmpeg_next::ffi::av_frame_ref(shared.as_mut_ptr(), frame.as_ptr()) };
    if status < 0 {
        return Err(crate::error::EngineError::Gpu(
            ffmpeg_next::Error::from(status).to_string(),
        ));
    }
    Ok(shared)
}
