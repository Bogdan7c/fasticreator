//! Смешанные кадры доходят до картинки: на замедлении, на ускорении и назад.
use super::*;
use crate::timeline::VisualStyle;
use crate::{
    test_support::*,
    timeline::{FrameFill, Pace, PlaybackSpeed, Stretch},
};
use std::path::{Path, PathBuf};

/// Тот же счётчик в кодеке, которого видеокарта не знает: кадры идут через память.
fn counter_in_memory() -> PathBuf {
    media(
        "counter-in-memory.nut",
        "-f lavfi -i color=black:s=640x360:r=30:d=6,format=yuv420p,geq=lum=16+mod(N*37\\,219):cb=128:cr=128 \
-c:v ffv1 -g 30 -color_range tv -colorspace bt709",
    )
}

fn blended(file: PathBuf, pace: Pace, start: f64) -> MediaSegment {
    let mut source = segment(file, start);
    source.pace = pace;
    source.frames = FrameFill::Blend;
    source
}

fn shown_by(source: MediaSegment) -> Timeline {
    let mut clip = clip(1, VisualContent::Media(source), VisualStyle::default());
    clip.range = range(0.0, 5.0);
    timeline(vec![vec![clip]])
}

/// На сколько кадра проекта позже его начала смотрят проверки.
const LATER: f64 = 0.003;

/// Яркость посередине кадра проекта с номером `index`.
fn brightness(renderer: &mut FrameRenderer, timeline: &Timeline, index: u32) -> f64 {
    // Чуть позже начала кадра: округление моментов не должно решать, какой кадр виден.
    let at = seconds((f64::from(index) + LATER) / 30.0);
    let frame = renderer.render(timeline, at, CANVAS).unwrap();
    assert_eq!(frame.issues, vec![]);
    f64::from(read_pixels(&frame).at(0.5, 0.5)[0])
}

/// Серые, смешанные как свет: доли в сумме дают единицу.
fn mixed(parts: impl IntoIterator<Item = (f64, f64)>) -> f64 {
    let mut total = [0.0; 3];
    for (gray, share) in parts {
        let light = color::from_screen([gray / 255.0; 3], color::Tone::SCREEN);
        total = [0, 1, 2].map(|channel| total[channel] + light[channel] * share);
    }
    color::to_screen(total, color::Tone::SCREEN)[0] * 255.0
}

/// Яркость в дробном месте файла: кадр плавно сменяется следующим.
fn between_frames(position: f64) -> f64 {
    let (frame, share) = (position.floor() as u32, position.fract());
    mixed([
        (counter_gray(frame), 1.0 - share),
        (counter_gray(frame + 1), share),
    ])
}

fn near(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= 5.0,
        "{what}: {actual} вместо {expected}"
    );
}

#[test]
fn slow_motion_flows_from_frame_to_frame_in_both_directions() {
    check_slow_motion(&counter_in_memory());
}

#[test]
fn slow_motion_flows_in_video_memory_too() {
    check_slow_motion(&counter());
}

#[test]
fn fast_frames_melt_together_and_a_paused_frame_stays_the_same() {
    check_fast_motion(&counter_in_memory());
}

/// Декодер обязан отдать столько поверхностей разом, сколько кадров смешивается.
#[test]
fn fast_frames_melt_together_in_video_memory_too() {
    check_fast_motion(&counter());
}

fn check_slow_motion(file: &Path) {
    let quarter = |numerator| {
        Pace::Steady(PlaybackSpeed {
            numerator,
            denominator: 4,
        })
    };
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let timeline = shown_by(blended(file.to_owned(), quarter(1), 1.0));
    for index in (0..40).chain([12, 11, 13]) {
        let expected = between_frames(30.0 + (f64::from(index) + LATER) / 4.0);
        near(
            brightness(&mut renderer, &timeline, index),
            expected,
            &format!("вперёд {index}"),
        );
    }
    let timeline = shown_by(blended(file.to_owned(), quarter(-1), 3.0));
    for index in 0..40_u32 {
        let expected = between_frames(90.0 - (f64::from(index) + LATER) / 4.0);
        near(
            brightness(&mut renderer, &timeline, index),
            expected,
            &format!("назад {index}"),
        );
    }
}

fn check_fast_motion(file: &Path) {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let average = |frames: std::ops::Range<u32>| {
        let count = f64::from(frames.end - frames.start);
        mixed(frames.map(|frame| (counter_gray(frame), 1.0 / count)))
    };
    let timeline = shown_by(blended(file.to_owned(), steady(3), 0.0));
    // Последние повторы — пауза и правка на ней: кадр рисуется заново.
    for index in (0..30).chain([29, 29, 28]) {
        near(
            brightness(&mut renderer, &timeline, index),
            average(index * 3..index * 3 + 3),
            &format!("вперёд {index}"),
        );
    }
    let timeline = shown_by(blended(file.to_owned(), steady(-3), 4.0));
    for index in (0..30).chain([29, 29]) {
        near(
            brightness(&mut renderer, &timeline, index),
            average(117 - index * 3..120 - index * 3),
            &format!("назад {index}"),
        );
    }
}

/// Плавный ход без смешивания: виден тот кадр файла, на который указывает скорость.
#[test]
fn a_varying_pace_shows_the_right_frames() {
    let stretch = |offset, source, speed| Stretch {
        offset: seconds(offset),
        source: seconds(source),
        speed,
    };
    let pace = Pace::Varying(
        [
            stretch(0.0, 0.0, 1.0),
            stretch(1.0, 1.0, 0.5),
            stretch(3.0, 2.0, 3.0),
        ]
        .as_slice()
        .into(),
    );
    let mut source = blended(counter_in_memory(), pace, 0.0);
    source.frames = FrameFill::Repeat;
    let timeline = shown_by(source);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    for (index, frame) in [(0, 0), (29, 29), (30, 30), (50, 40), (91, 63), (110, 120)] {
        near(
            brightness(&mut renderer, &timeline, index),
            counter_gray(frame),
            &format!("{index}"),
        );
    }
}
