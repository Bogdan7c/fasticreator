#![allow(clippy::unwrap_used)]
//! Записанное видео читается обычным монтажом и показывает то же, что записали.
use super::*;
use crate::{
    test_support::{clip, gpu, read_pixels, segment, timeline},
    timeline::{VisualContent, VisualStyle},
};
use gpu::{Format, Purpose, Size};

const SIDE: PixelSize = PixelSize {
    width: 320,
    height: 192,
};

/// Плавный переход цвета, свой у каждого кадра.
fn color(frame: usize, column: u32, row: u32) -> [u8; 3] {
    [
        (column * 200 / SIDE.width) as u8 + 20,
        (row * 200 / SIDE.height) as u8 + 20,
        40 + frame as u8 * 20,
    ]
}

fn picture(frame: usize) -> Texture {
    let bytes: Vec<u8> = (0..SIDE.height)
        .flat_map(|row| {
            (0..SIDE.width).flat_map(move |column| {
                let [red, green, blue] = color(frame, column, row);
                [red, green, blue, 255]
            })
        })
        .collect();
    let size = Size::new(SIDE.width, SIDE.height);
    let stride = SIDE.width as usize * 4;
    gpu()
        .upload_texture(Purpose::Source, size, Format::Rgba8, &bytes, stride)
        .unwrap()
}

#[test]
#[ignore = "кодирует на видеокарте: только отдельным процессом"]
fn a_film_shows_the_frames_that_were_written() {
    const FRAMES: usize = 9;
    let path = std::env::temp_dir().join(format!("fasticut-film-{}.mov", std::process::id()));
    let mut writer = FilmWriter::create(gpu(), &path, SIDE, FilmQuality::Balanced).unwrap();
    for frame in 0..FRAMES {
        writer.add(&picture(frame)).unwrap();
        assert!(!path.exists(), "недописанный файл не виден");
    }
    writer.finish().unwrap();
    let only = clip(
        1,
        VisualContent::Media(segment(path.clone(), 0.0)),
        VisualStyle::default(),
    );
    let mut montage = timeline(vec![vec![only]]);
    montage.canvas = SIDE;
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    // Не по порядку: каждый кадр читается сам по себе.
    for frame in [4, 0, 8, 7, 1] {
        let shown = renderer.render(&montage, film_moment(frame), SIDE).unwrap();
        assert!(shown.issues.is_empty(), "{:?}", shown.issues);
        assert!(shown.software_decoded.is_empty());
        let pixels = read_pixels(&shown);
        for (column, row) in [(40, 40), (160, 96), (300, 170)] {
            let found = pixels.at(
                f64::from(column) / f64::from(SIDE.width) + 0.001,
                f64::from(row) / f64::from(SIDE.height) + 0.001,
            );
            let wanted = color(frame, column, row);
            let miss = (0..3).map(|channel| found[channel].abs_diff(wanted[channel]));
            assert!(miss.max().unwrap() <= 3, "{frame}: {found:?} {wanted:?}");
        }
    }
    std::fs::remove_file(path).unwrap();
}
