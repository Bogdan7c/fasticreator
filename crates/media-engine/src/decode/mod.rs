//! Чтение исходных файлов.
pub(crate) mod audio;
pub(crate) mod video;

use crate::time::MediaTime;
use ffmpeg_next::{Rational, ffi, format};

/// Начало файла в единицах потока. Отсчёт общий для видео и звука: если звук начинается
/// чуть позже картинки, этот сдвиг сохраняется и губы не расходятся со словами.
fn stream_origin(input: &format::context::Input, time_base: Rational) -> i64 {
    // SAFETY: контекст открыт и жив на время чтения одного поля.
    let start = unsafe { (*input.as_ptr()).start_time };
    if start == ffi::AV_NOPTS_VALUE {
        return 0;
    }
    // Время контейнера FFmpeg измеряет в микросекундах.
    let microseconds = Rational::new(1, ffi::AV_TIME_BASE as i32);
    MediaTime::from_stream_units(start, microseconds).to_stream_units(time_base)
}
