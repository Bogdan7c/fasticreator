#![allow(clippy::unwrap_used)]
//! Записанное видео читается обычным монтажом и показывает то же, что записали.
use super::*;
use crate::{
    decode::stream::DecodePath,
    render::{FrameRenderer, RenderPace},
    test_support::{clip, gpu, read_pixels, read_texture, segment, timeline},
    timeline::{VisualContent, VisualStyle},
};
use gpu::{Format, Purpose, Size};
use std::io::Write as _;

pub(super) const SIDE: PixelSize = PixelSize {
    width: 320,
    height: 192,
};

/// Плавный переход цвета, свой у каждого кадра.
pub(super) fn color(frame: usize, column: u32, row: u32) -> [u8; 3] {
    [
        (column * 200 / SIDE.width) as u8 + 20,
        (row * 200 / SIDE.height) as u8 + 20,
        40 + frame as u8 * 20,
    ]
}

pub(super) fn picture(frame: usize) -> Texture {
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

/// Насколько найденный цвет дальше от записанного, чем положено.
fn check(pixels: &crate::test_support::Pixels, frame: usize, allowed: u8) {
    for (column, row) in [(40, 40), (160, 96), (300, 170)] {
        let found = pixels.at(
            f64::from(column) / f64::from(SIDE.width) + 0.001,
            f64::from(row) / f64::from(SIDE.height) + 0.001,
        );
        let wanted = color(frame, column, row);
        let miss = (0..3).map(|channel| found[channel].abs_diff(wanted[channel]));
        assert!(
            miss.max().unwrap() <= allowed,
            "{frame}: {found:?} {wanted:?}"
        );
    }
}

/// Не по порядку: каждый кадр читается сам по себе.
const JUMPS: [usize; 5] = [4, 0, 8, 7, 1];

fn written(format: FilmFormat) -> std::path::PathBuf {
    let name = format!("fasticreator-film-{}-{}", format.key(), std::process::id());
    let path = std::env::temp_dir().join(name);
    let style = FilmStyle {
        format,
        quality: FilmQuality::Balanced,
    };
    let mut writer = FilmWriter::create_by(gpu(), &path, SIDE, &style.into(), STEADY_RATE).unwrap();
    for frame in 0..9 {
        writer.add(&picture(frame)).unwrap();
        assert!(!path.exists(), "недописанный файл не виден");
    }
    Box::new(writer).finish().unwrap();
    path
}

/// Записанный ролик читает видеокарта, и показывает он то же самое.
fn comes_back(format: FilmFormat) {
    let path = written(format);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    for frame in JUMPS {
        let shown = renderer.prepared_picture(&path, film_moment(frame), SIDE);
        let (shown, decoded) = shown.unwrap().unwrap();
        assert_eq!(decoded, DecodePath::Gpu);
        check(&read_texture(&shown), frame, 2);
    }
    std::fs::remove_file(path).unwrap();
}

/// Каждый формат — отдельная проверка, потому что кодеру нужен свежий процесс.
macro_rules! formats_come_back {
    ($($name:ident: $format:ident,)*) => {$(
        #[test]
        #[ignore = "кодирует на видеокарте: только отдельным процессом"]
        fn $name() {
            comes_back(FilmFormat::$format);
        }
    )*};
}

formats_come_back! {
    film_in_hevc: Hevc,
    film_in_sparse_hevc: HevcSparse,
    film_in_av1: Av1,
    film_in_h264: H264,
    film_in_prores_light: ProResLight,
    film_in_prores: ProRes,
    film_in_prores_high: ProResHigh,
    film_in_apv: Apv,
}

#[test]
#[ignore = "кодирует на видеокарте: только отдельным процессом"]
fn a_film_plays_in_an_ordinary_montage() {
    let path = written(FilmFormat::default());
    let only = clip(
        1,
        VisualContent::Media(segment(path.clone(), 0.0)),
        VisualStyle::default(),
    );
    let mut montage = timeline(vec![vec![only]]);
    montage.canvas = SIDE;
    montage.material_frame = montage.canvas;
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    for frame in JUMPS {
        let shown = renderer.render(&montage, film_moment(frame), SIDE).unwrap();
        assert!(shown.issues.is_empty(), "{:?}", shown.issues);
        assert!(shown.software_decoded.is_empty());
        check(&read_pixels(&shown), frame, 2);
    }
    std::fs::remove_file(path).unwrap();
}

/// Печатает замер: `FASTICREATOR_FILM_FORMAT=apv cargo test … trial_of_a_format -- --ignored --nocapture`.
#[test]
#[ignore = "кодирует на видеокарте: только отдельным процессом"]
fn trial_of_a_format() {
    let key = std::env::var("FASTICREATOR_FILM_FORMAT").unwrap_or_else(|_| "hevc".into());
    let folder = std::env::temp_dir().join(format!("fasticreator-trial-{}", std::process::id()));
    let style = FilmStyle {
        format: FilmFormat::from_key(&key).unwrap(),
        quality: FilmQuality::Balanced,
    };
    let stop = std::sync::atomic::AtomicBool::new(false);
    let judged = try_format(&gpu(), &folder, style, &stop, &mut |_| ()).unwrap();
    let Judged::Works(trial) = judged else {
        panic!("{judged:?}");
    };
    println!(
        "{key:12} {:.3} МБ | запись {:.2} мс | чтение {:.2} мс",
        trial.frame_bytes as f64 / 1e6,
        trial.write.as_secs_f64() * 1000.0,
        trial.read.as_secs_f64() * 1000.0,
    );
    assert!(trial.frame_bytes > 5_000, "картинка не пустая");
    assert_eq!(
        std::fs::read_dir(&folder).unwrap().count(),
        0,
        "проба убрала за собой"
    );
    std::fs::remove_dir(folder).unwrap();
}

/// Ролик, который пишет сама программа FFmpeg: видеоблок в общем процессе проверок трогать нельзя.
struct PlainFilm {
    path: std::path::PathBuf,
    size: PixelSize,
    points: Vec<u8>,
}

impl Film for PlainFilm {
    fn add(&mut self, picture: &gpu::Texture) -> crate::error::Result<()> {
        self.points
            .extend(gpu().read_texture(picture).unwrap().bytes);
        Ok(())
    }

    fn matrix(&self) -> FilmMatrix {
        FilmMatrix::Bt709
    }

    fn finish_in_steps(self: Box<Self>, step: Step<'_>) -> crate::error::Result<()> {
        let size = format!("{}x{}", self.size.width, self.size.height);
        let mut program = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgbaf16le",
            ])
            .args(["-s", &size, "-r", "30", "-i", "-"])
            .args([
                "-vf",
                "scale=out_color_matrix=bt709:out_range=tv,format=yuv444p10le",
            ])
            .args([
                "-c:v",
                "ffv1",
                "-colorspace",
                "bt709",
                "-color_range",
                "tv",
                "-f",
                "nut",
            ])
            .arg(&self.path)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        program
            .stdin
            .take()
            .unwrap()
            .write_all(&self.points)
            .unwrap();
        assert!(program.wait().unwrap().success());
        step()
    }
}

pub(crate) fn plain_film(
    path: &Path,
    size: PixelSize,
    _: f64,
) -> crate::error::Result<Box<dyn Film>> {
    Ok(Box::new(PlainFilm {
        path: path.to_owned(),
        size,
        points: Vec::new(),
    }))
}
