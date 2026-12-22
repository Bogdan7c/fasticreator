//! Чтение исходных файлов.
pub(crate) mod audio;
mod audio_entry;
mod audio_source;
mod backward;
mod frame_grid;
pub(crate) mod plain_sound;
pub(crate) mod stream;
pub(crate) mod stretch;
pub(crate) mod video;

use crate::time::MediaTime;
use ffmpeg_next::{Rational, ffi, format, media};

/// Начало файла в единицах потока. Отсчёт общий для видео и звука: если звук начинается
/// чуть позже картинки, этот сдвиг сохраняется и губы не расходятся со словами.
fn stream_origin(input: &format::context::Input, time_base: Rational) -> i64 {
    // SAFETY: контекст открыт и жив на время чтения одного поля.
    let start = unsafe { (*input.as_ptr()).start_time };
    if start == ffi::AV_NOPTS_VALUE {
        return 0;
    }
    // Время контейнера FFmpeg измеряет в микросекундах.
    let microseconds = Rational::new(1, ffi::AV_TIME_BASE);
    MediaTime::from_stream_units(start, microseconds).to_stream_units(time_base)
}

/// Поток с настоящим видео. Обложка в MP3 или M4A для FFmpeg тоже «видео», но для монтажа
/// такой файл — звук, поэтому обложки пропускаются.
pub(crate) fn video_stream(input: &format::context::Input) -> Option<format::stream::Stream<'_>> {
    let is_cover = |stream: &format::stream::Stream<'_>| {
        stream
            .disposition()
            .contains(format::stream::Disposition::ATTACHED_PIC)
    };
    let best = input.streams().best(media::Type::Video)?;
    if !is_cover(&best) {
        return Some(best);
    }
    input
        .streams()
        .find(|stream| stream.parameters().medium() == media::Type::Video && !is_cover(stream))
}
