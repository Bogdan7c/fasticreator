//! С какими библиотеками собран движок: отчёт о беде называет их версии.
use ffmpeg_next as ffmpeg;

/// Библиотеки FFmpeg и их версии. Версии те, что загружены сейчас, а не те, с которыми программу собирали.
pub fn libraries() -> [(&'static str, String); 5] {
    [
        ("libavcodec", ffmpeg::codec::version()),
        ("libavformat", ffmpeg::format::version()),
        ("libavfilter", ffmpeg::filter::version()),
        ("libswresample", ffmpeg::software::resampling::version()),
        ("libavutil", ffmpeg::util::version()),
    ]
    .map(|(name, version)| (name, words_of(version)))
}

/// FFmpeg складывает версию в одно число: старшая, младшая и правка.
fn words_of(version: u32) -> String {
    format!(
        "{}.{}.{}",
        version >> 16,
        (version >> 8) & 0xff,
        version & 0xff
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_told_the_way_ffmpeg_tells_them() {
        assert_eq!(words_of((62 << 16) | (11 << 8) | 100), "62.11.100");
        for (name, version) in libraries() {
            assert!(!version.starts_with("0."), "{name} {version}");
        }
    }
}
