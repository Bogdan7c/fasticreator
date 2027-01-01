//! Съёмка камер от файла до готового кадра: Log, полная цветность, глубина и прозрачность.
//! Всё это декодирует процессор, поэтому проверки идут и на программном Vulkan.
use super::*;
use crate::{test_support::*, timeline::*};
use color::Profile;
use std::path::PathBuf;

const COLUMNS: u32 = 8;
const ROWS: u32 = 4;

/// Таблица, похожая на съёмку в 4:2:2: числа файла ничего не говорят о своей кривой.
fn log_chart(range: &str, luma: &str, chroma: u32) -> PathBuf {
    media(
        "log-chart.mkv",
        &format!(
            "-f lavfi -i color=gray:s=640x360:r=30:d=1,format=yuv422p10le,\
setparams=range={range}:colorspace=bt709:color_primaries=bt709:color_trc=bt709,\
geq=lum={luma}:cb=512+(floor(Y*4/H)-1)*{chroma}:cr=512-(floor(Y*4/H)-1)*{chroma} \
-c:v ffv1 -colorspace bt709 -color_range {range}"
        ),
    )
}

fn draw(file: PathBuf, profile: Option<Profile>, stops: f64) -> Pixels {
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    draw_with(&mut renderer, file, profile, stops)
}

fn draw_with(
    renderer: &mut FrameRenderer,
    file: PathBuf,
    profile: Option<Profile>,
    stops: f64,
) -> Pixels {
    let mut source = segment(file, 0.0);
    source.profile = profile;
    let mut shown = clip(1, VisualContent::Media(source), VisualStyle::default());
    if stops != 0.0 {
        shown.effects = vec![effect("correction", &[("exposure", stops as f32)])].into();
    }
    let frame = renderer
        .render(&timeline(vec![vec![shown]]), seconds(0.5), CANVAS)
        .unwrap();
    assert_eq!(frame.issues, vec![]);
    read_pixels(&frame)
}

/// Что обязан показать экран для клетки таблицы, снятой с профилем `profile`.
fn expected(profile: Profile, full_range: bool, column: u32, row: u32, gain: f64) -> [u8; 3] {
    let luma = f64::from(column) / f64::from(COLUMNS);
    let span = if full_range { 1023.0 } else { 896.0 };
    let blue = (f64::from(row) - 1.0) * 30.0 / span;
    let red = -blue;
    // Обратный перевод YCbCr по BT.709.
    let signal = [
        luma + 1.5748 * red,
        luma - 0.187_324 * blue - 0.468_124 * red,
        luma + 1.8556 * blue,
    ];
    let recording = profile.recording();
    let color::Curve::Log(curve) = recording.curve else {
        panic!("{profile:?} — не Log");
    };
    let (scale, shift) = recording.levels.from_signal(full_range);
    let light = signal.map(|value| curve.decode(value * scale + shift));
    let light = color::conversion(recording.primaries, color::WORKING)
        .apply(light)
        .map(|value| value * gain);
    color::to_screen(light, recording.tone()).map(|value| (value * 255.0).round() as u8)
}

fn check(pixels: &Pixels, profile: Profile, full_range: bool, gain: f64) {
    for (column, row) in (0..COLUMNS).flat_map(|column| (0..ROWS).map(move |row| (column, row))) {
        let middle = |index: u32, count: u32| (f64::from(index) + 0.5) / f64::from(count);
        let actual = pixels.at(middle(column, COLUMNS), middle(row, ROWS));
        let expected = expected(profile, full_range, column, row, gain);
        let gap = actual.iter().zip(expected).map(|(a, b)| a.abs_diff(b));
        assert!(
            gap.max() <= Some(3),
            "{profile:?}, клетка {column} {row}: {actual:?} вместо {expected:?}"
        );
    }
}

#[test]
fn every_camera_profile_matches_its_formula() {
    let limited = log_chart("tv", "64+876*floor(X*8/W)/8", 30);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    for profile in Profile::ALL.into_iter().filter(|profile| profile.is_log()) {
        let pixels = draw_with(&mut renderer, limited.clone(), Some(profile), 0.0);
        check(&pixels, profile, false, 1.0);
    }
}

#[test]
fn a_full_range_recording_is_not_stretched_twice() {
    let full = log_chart("pc", "1023*floor(X*8/W)/8", 30);
    for profile in [Profile::SLog3Cine, Profile::FilmGen5] {
        check(&draw(full.clone(), Some(profile), 0.0), profile, true, 1.0);
    }
}

/// Пересвет в Log возвращается экспозицией так же, как в HDR.
#[test]
fn a_log_recording_keeps_its_highlights_for_exposure() {
    let file = log_chart("tv", "64+876*floor(X*8/W)/8", 30);
    let darker = draw(file, Some(Profile::SLog3Cine), -3.0);
    check(&darker, Profile::SLog3Cine, false, 0.125);
}

/// Профиль меняют на стоящем кадре: файл при этом заново не читается, а картинка обязана смениться.
#[test]
fn changing_the_profile_changes_a_paused_frame() {
    let file = log_chart("tv", "64+876*floor(X*8/W)/8", 30);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let flat = draw_with(&mut renderer, file.clone(), None, 0.0).at(0.44, 0.4);
    let developed = draw_with(&mut renderer, file.clone(), Some(Profile::VLog), 0.0);
    check(&developed, Profile::VLog, false, 1.0);
    assert_ne!(developed.at(0.44, 0.4), flat);
    assert_eq!(
        draw_with(&mut renderer, file, None, 0.0).at(0.44, 0.4),
        flat
    );
}

/// Ролик камеры, которая пишет MJPEG: цвет в нём лежит как в снимке, в BT.601 и во всех кодах. Кадр крупный: мелкий приняли бы за BT.601 и без пометки.
fn film_of_a_jpeg_camera(pixels: &str) -> PathBuf {
    media(
        &format!("jpeg-camera-{pixels}.avi"),
        &format!(
            "-f lavfi -i color=0xC83C28:s=1280x720:r=30:d=1,\
scale=out_color_matrix=bt601:out_range=pc,format={pixels} -c:v mjpeg -q:v 2"
        ),
    )
}

fn keeps_the_colour_of_a_jpeg_camera(pixels: &str) {
    let shown = draw(film_of_a_jpeg_camera(pixels), None, 0.0);
    assert_color(shown.at(0.5, 0.5), [0xC8, 0x3C, 0x28]);
}

/// Полный и половинный цвет видеоблоку не по силам: такой файл читает процессор.
#[test]
fn a_film_of_a_jpeg_camera_keeps_its_colours() {
    for pixels in ["yuvj422p", "yuvj444p"] {
        keeps_the_colour_of_a_jpeg_camera(pixels);
    }
}

/// Самый обычный MJPEG читает видеоблок.
#[test]
fn a_usual_film_of_a_jpeg_camera_keeps_its_colours_too() {
    keeps_the_colour_of_a_jpeg_camera("yuvj420p");
}

/// Полосы шириной в один пиксель: при урезанной цветности соседи окрасили бы друг друга.
#[test]
fn full_chroma_keeps_thin_coloured_lines() {
    let lines = media(
        "thin-lines.mkv",
        "-f lavfi -i color=gray:s=640x360:r=30:d=1,format=yuv444p12le,\
setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709,\
geq=lum=1600:cb=2048:cr=2048+800*mod(X\\,2) \
-c:v ffv1 -colorspace bt709 -color_range tv",
    );
    let pixels = draw(lines, None, 0.0);
    let red = |x: u32| pixels.at((f64::from(x) + 0.5) / 640.0, 0.5)[0];
    let (gray, coloured) = (red(320), red(321));
    assert!(coloured > gray + 80, "{gray} {coloured}");
}

/// Прозрачность глубже 8 бит: плотное место плотное, половина — половина.
#[test]
fn deep_transparency_survives() {
    let file = media(
        "deep-alpha.mkv",
        "-f lavfi -i color=white:s=640x360:r=30:d=1,format=yuva444p10le,\
setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709,\
geq=lum=940:cb=512:cr=512:a=if(lt(X\\,320)\\,1023\\,512) \
-c:v ffv1 -colorspace bt709 -color_range tv",
    );
    let pixels = draw(file, None, 0.0);
    assert_color(pixels.at(0.25, 0.5), [255; 3]);
    assert_color(pixels.at(0.75, 0.5), [128; 3]);
}

/// Ручной замер: `FASTICREATOR_BENCH_VIDEO=файл`, кадры подряд на холсте Full HD.
#[test]
#[ignore = "замер скорости на своём файле"]
fn bench_one_camera_file() {
    let file = PathBuf::from(std::env::var_os("FASTICREATOR_BENCH_VIDEO").expect("нужен файл"));
    let mut source = segment(file, 0.0);
    source.profile = Some(Profile::SLog3Cine);
    let mut shown = clip(1, VisualContent::Media(source), VisualStyle::default());
    shown.range = range(0.0, 1000.0);
    let timeline = timeline(vec![vec![shown]]);
    let canvas = PixelSize {
        width: 1920,
        height: 1080,
    };
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    renderer.render(&timeline, seconds(0.0), canvas).unwrap();
    const FRAMES: u32 = 100;
    let started = std::time::Instant::now();
    for index in 1..=FRAMES {
        let at = seconds(f64::from(index) / 59.94);
        assert_eq!(renderer.render(&timeline, at, canvas).unwrap().issues, []);
        // Экспорт и превью ждут каждый кадр, поэтому замер тоже ждёт.
        finish_gpu_work();
    }
    println!(
        "{:.0} кадров/с",
        f64::from(FRAMES) / started.elapsed().as_secs_f64()
    );
}

/// Кадры для просмотра глазами: `FASTICREATOR_GALLERY=папка`, `FASTICREATOR_CAMERA_FILES=файл=профиль;…`.
#[test]
#[ignore = "картинки для просмотра"]
fn camera_gallery() {
    let folder = PathBuf::from(std::env::var("FASTICREATOR_GALLERY").unwrap());
    let list = std::env::var("FASTICREATOR_CAMERA_FILES").unwrap();
    for (index, entry) in list.split(';').enumerate() {
        let (file, key) = entry.rsplit_once('=').expect("файл=профиль");
        let profile = Profile::from_key(key);
        assert!(profile.is_some() || key == "none", "нет профиля {key}");
        let raw = folder.join(format!("{index}-{key}.rgba"));
        std::fs::write(raw, draw(file.into(), profile, 0.0).tight()).unwrap();
    }
}
