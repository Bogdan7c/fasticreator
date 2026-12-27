use super::*;
use crate::{
    decode::{
        stream::Footage,
        video::{Direction, VideoReader},
    },
    test_support::*,
};

const FRAME_RATE: i64 = 30;
const FRAMES: i64 = 300;

/// Один ключевой кадр на весь файл: худший случай для обратного хода.
fn single_key_frame() -> std::path::PathBuf {
    media(
        "one-key.mp4",
        "-f lavfi -i testsrc2=s=320x180:r=30:d=10 -c:v libx264 -preset veryfast -g 300 -bf 2 -pix_fmt yuv420p",
    )
}

fn frame_start(index: i64) -> MediaTime {
    MediaTime::from_ticks(crate::time::TICKS_PER_SECOND / FRAME_RATE * index)
}

/// Середина кадра: ошибка на кадр в любую сторону видна.
fn middle(index: i64) -> MediaTime {
    frame_start(index).saturating_add(MediaTime::from_ticks(
        crate::time::TICKS_PER_SECOND / FRAME_RATE / 2,
    ))
}

#[test]
fn every_frame_comes_in_reverse_order_without_long_stops() {
    let mut reader = BackwardReader::open(&single_key_frame(), Footage::Imported, 0).unwrap();
    let mut hardest = 0;
    for index in (0..FRAMES).rev() {
        let before = reader.stream.decoded_frames();
        reader.read_to(middle(index)).unwrap();
        let at = reader.visible_at(middle(index)).unwrap().0.at;
        assert_eq!(at, frame_start(index), "кадр {index}");
        if index < FRAMES - 2 {
            hardest = hardest.max(reader.stream.decoded_frames() - before);
        }
        let held = reader.shown.frames.len()
            + reader
                .preparing
                .as_ref()
                .map_or(0, |batch| batch.frames.len());
        assert!(held <= *KEPT_FRAMES.end(), "{held} кадров в памяти");
    }
    // Чтение прошлой пачки размазано по показу текущей.
    assert!(hardest <= 12, "{hardest} кадров за один показ");
}

#[test]
fn any_moment_shows_the_same_frame_in_both_directions() {
    let path = single_key_frame();
    let mut backward = VideoReader::open(&path, Footage::Imported, Direction::Backward, 0).unwrap();
    let mut forward = VideoReader::open(&path, Footage::Imported, Direction::Forward, 0).unwrap();
    let past_the_end = FRAMES + 40;
    for index in [150, 149, 151, 20, 0, 299, past_the_end, 298, 60, 61, 62, 10] {
        let at = middle(index);
        let shown =
            |reader: &mut VideoReader| reader.frame_at(at).unwrap().unwrap().frame.timestamp();
        assert_eq!(shown(&mut backward), shown(&mut forward), "кадр {index}");
    }
}

#[test]
fn sound_that_starts_first_shows_the_first_frame() {
    let path = media(
        "late-video.mkv",
        "-f lavfi -i sine=duration=3 -itsoffset 1 -f lavfi -i testsrc2=s=320x180:r=30:d=2 -c:v libx264 -c:a pcm_s16le",
    );
    let mut reader = BackwardReader::open(&path, Footage::Imported, 0).unwrap();
    for at in [1.5, 1.4, 1.02, 0.9, 0.5, 0.0] {
        reader.read_to(seconds(at)).unwrap();
        let shown = reader.visible_at(seconds(at)).unwrap().0.at;
        let expected = if at < 1.0 { 1.0 } else { at };
        assert!((shown.as_secs_f64() - expected).abs() < 0.034, "{at}");
    }
}
