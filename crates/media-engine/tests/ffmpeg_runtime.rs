//! Проверка, что движок связан с той версией FFmpeg, под которую написан.

/// Старший номер libavfilter в FFmpeg 9.x.
const EXPECTED_AVFILTER_MAJOR: u32 = 12;

#[test]
fn linked_ffmpeg_is_the_expected_release_and_has_required_filters() {
    ffmpeg_next::init().expect("FFmpeg должен инициализироваться");
    // Номер упакован как major << 16 | minor << 8 | micro.
    assert_eq!(
        ffmpeg_next::filter::version() >> 16,
        EXPECTED_AVFILTER_MAJOR
    );
    for name in [
        "overlay", "scale", "crop", "rotate", "eq", "xfade", "drawtext", "amix", "atempo",
    ] {
        assert!(
            ffmpeg_next::filter::find(name).is_some(),
            "нет фильтра {name}"
        );
    }
}
