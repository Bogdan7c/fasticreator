//! Проба формата: как быстро эта видеокарта пишет и читает его и сколько места он займёт.
//!
//! Проба идёт секунды, а с медленным кодером и минуты, поэтому на каждом шаге рассказывает о себе. Там же её задерживают, пока видеокарта нужна показу, и
//! останавливают.
//!
//! ВНИМАНИЕ: проба пишет, поэтому ей тоже нужен свой свежий процесс, один на формат.
use super::{Film, FilmRecipe, FilmStyle, FilmWriter, OpenFilm, film_moment};
use crate::{
    course::Course,
    decode::stream::DecodePath,
    error::{EngineError, Result},
    render::{FrameRenderer, RenderPace},
    timeline::PixelSize,
};
use gpu::{Format, Gpu, GpuFault, Purpose, Size, Texture};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};

/// Размер самого частого проекта.
const FULL_HD: PixelSize = PixelSize {
    width: 1920,
    height: 1080,
};
/// Картинка едет, как при спокойной съёмке, и у каждого кадра своё зерно: иначе форматы, где кадры
/// опираются на соседние, показали бы невозможную экономию.
const STEPS: usize = 8;
const STEP: u32 = 3;
/// Какая часть кадра каждый раз новая: люди, листва, вода. С этой долей размер совпал с настоящей
/// съёмкой и у тех форматов, где кадры опираются на соседние.
const UNPREDICTABLE: f32 = 0.2;
/// Первые кадры собирают шейдеры и заполняют очередь: в счёт они не идут.
const WARM_UP: usize = 6;
const FRAMES: usize = 48;
const BYTES: usize = 4;
/// Сколько кадров в секунде у пробной съёмки.
const USUAL_RATE: f64 = 30.0;

/// Что показала проба.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilmTrial {
    /// Сколько байт занимает кадр 1920 × 1080.
    pub frame_bytes: u64,
    pub write: Duration,
    pub read: Duration,
}

/// Чем кончилась проба, которая состоялась. Не состоялась — это ошибка, и о записи она не говорит ничего.
#[derive(Debug)]
pub enum Judged {
    Works(FilmTrial),
    /// Видеокарта или кодер с такой записью не справились, и в другой раз было бы то же.
    Unfit(EngineError),
}

/// Пробный ролик, который не должен остаться на диске.
struct Scrap(PathBuf);

impl Drop for Scrap {
    fn drop(&mut self) {
        // До записи дело могло и не дойти: тогда удалять нечего.
        if let Err(error) = std::fs::remove_file(&self.0)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("Пробный ролик {} не удалён: {error}", self.0.display());
        }
    }
}

/// Пишет ролик в папку `folder`, читает его и убирает за собой. `progress` зовут на каждом шаге: пока он не вернётся, проба стоит, и это время в замер не идёт.
pub fn try_format(
    gpu: &Gpu,
    folder: &Path,
    style: FilmStyle,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Judged> {
    let recipe = FilmRecipe::from(style);
    try_with(gpu, folder, (&recipe, Reader::OnlyCard), cancel, progress)
}

/// То же для записи, которую описал владелец: такой ролик может читать и процессор.
pub fn try_recipe(
    gpu: &Gpu,
    folder: &Path,
    recipe: &FilmRecipe,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Judged> {
    try_with(gpu, folder, (recipe, Reader::Any), cancel, progress)
}

fn try_with(
    gpu: &Gpu,
    folder: &Path,
    (recipe, reader): (&FilmRecipe, Reader),
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Judged> {
    let open = |path: &Path, size, rate| -> Result<Box<dyn Film>> {
        let writer = FilmWriter::create_by(gpu.clone(), path, size, recipe, rate)?;
        Ok(Box::new(writer))
    };
    let scene = Scene {
        folder,
        size: FULL_HD,
        reader,
    };
    trial(gpu, &scene, &open, Course::new(COURSE, cancel, progress))
}

/// Кому разрешено читать пробный ролик.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reader {
    OnlyCard,
    Any,
}

/// Что и где снимают.
struct Scene<'a> {
    folder: &'a Path,
    size: PixelSize,
    reader: Reader,
}

/// Шаги пробы: нарисовать картинки, записать кадры и дважды их прочесть.
const COURSE: usize = STEPS + FRAMES + 2 * FRAMES;

fn trial(
    gpu: &Gpu,
    scene: &Scene<'_>,
    open: OpenFilm<'_>,
    mut course: Course<'_>,
) -> Result<Judged> {
    match measured(gpu, scene, open, &mut course) {
        Ok(trial) => Ok(Judged::Works(trial)),
        // После потерянной видеокарты отказывает и исправный кодер.
        Err(error) if blames_the_film(&error) && gpu.lost().is_none() => Ok(Judged::Unfit(error)),
        Err(error) => Err(error),
    }
}

/// Говорит ли эта ошибка о самой записи. Место на диске, память, занятая или потерянная видеокарта и остановка о ней молчат: винят её, только когда отказал кодер
/// или готовый ролик не прочёлся.
fn blames_the_film(error: &EngineError) -> bool {
    match error {
        EngineError::Encode(reason) => !tells_of_memory(reason),
        EngineError::InvalidRequest(_)
        | EngineError::Open { .. }
        | EngineError::NoStream { .. }
        | EngineError::Decode { .. } => true,
        EngineError::Gpu(failure) => failure.fault == GpuFault::Other,
        _ => false,
    }
}

/// Кодер отказывает и тогда, когда ему не хватило памяти, а узнать об этом можно лишь по словам FFmpeg.
fn tells_of_memory(reason: &str) -> bool {
    let errno = ffmpeg_next::ffi::ENOMEM;
    reason.ends_with(&ffmpeg_next::Error::Other { errno }.to_string())
}

fn measured(
    gpu: &Gpu,
    scene: &Scene<'_>,
    open: OpenFilm<'_>,
    course: &mut Course<'_>,
) -> Result<FilmTrial> {
    let folder = scene.folder;
    std::fs::create_dir_all(folder).map_err(|error| EngineError::Output {
        path: folder.to_owned(),
        reason: error.to_string(),
    })?;
    let name = format!("trial-{}", std::process::id());
    let film = Scrap(folder.join(name));
    let pictures = moving_scene(gpu, scene.size, course)?;
    // Туда и обратно: в точке поворота картинка не прыгает.
    let there_and_back = (0..STEPS).chain((1..STEPS - 1).rev()).cycle();
    let mut writer = open(&film.0, scene.size, USUAL_RATE)?;
    let mut watch = course.watch();
    for (index, step) in there_and_back.take(FRAMES).enumerate() {
        if index == WARM_UP {
            watch = course.watch();
        }
        writer.add(&pictures[step])?;
        course.step()?;
    }
    writer.finish_in_steps(&mut || course.is_alive())?;
    let write = watch.worked(course) / (FRAMES - WARM_UP) as u32;
    let bytes = std::fs::metadata(&film.0).map_err(|error| EngineError::Output {
        path: film.0.clone(),
        reason: error.to_string(),
    })?;
    Ok(FilmTrial {
        frame_bytes: bytes.len() / FRAMES as u64,
        write,
        read: reading_time(gpu, &film.0, scene.reader, course)?,
    })
}

/// За сколько кадр появляется в видеопамяти, когда их показывают подряд. Ролик проигрывается
/// дважды: первый раз видеокарта только просыпается и набирает частоту.
fn reading_time(
    gpu: &Gpu,
    film: &Path,
    reader: Reader,
    course: &mut Course<'_>,
) -> Result<Duration> {
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let mut watch = course.watch();
    for index in (0..FRAMES).chain(0..FRAMES) {
        // Первый кадр каждого круга ищут по файлу, поэтому счёт идёт со второго.
        if index == 1 {
            watch = course.watch();
        }
        match renderer.decode_prepared(film, film_moment(index))? {
            Some(DecodePath::Gpu) => {}
            Some(DecodePath::Software) if reader == Reader::Any => {}
            Some(DecodePath::Software) => {
                return Err(EngineError::Gpu("ролик читает только процессор".into()));
            }
            None => return Err(EngineError::Encode(format!("в ролике нет кадра {index}"))),
        }
        course.step()?;
    }
    Ok(watch.worked(course) / (FRAMES - 1) as u32)
}

/// Сцена, у которой мелкого и крупного столько же, сколько у настоящей съёмки: по гладкому
/// переходу или по чистому шуму размер кадра вышел бы неправдой.
fn moving_scene(gpu: &Gpu, size: PixelSize, course: &mut Course<'_>) -> Result<Vec<Texture>> {
    let wide = size.width + STEPS as u32 * STEP;
    let stride = wide as usize * BYTES;
    let scene = scene(wide, size.height, 0);
    let lively = (size.height as f32 * UNPREDICTABLE) as u32;
    (0..STEPS)
        .map(|step| {
            let mut grainy = scene_with_news(&scene, wide, lively, step as u32);
            for (place, point) in (0..).zip(&mut grainy) {
                let grain = (chance(place, step as u32, 1, 3) * GRAIN) as u8;
                *point = point.map(|channel| channel.saturating_add(grain));
            }
            let start = step * STEP as usize;
            // Последней строке хвоста до полного шага не хватает: ей он и не нужен.
            let rows = grainy[start..].as_flattened();
            let size = Size::new(size.width, size.height);
            let picture = gpu.upload_texture(Purpose::Source, size, Format::Rgba8, rows, stride)?;
            course.step()?;
            Ok(picture)
        })
        .collect()
}

/// Та же сцена, где верхние `lively` строк свои у каждого шага.
fn scene_with_news(whole: &[[u8; BYTES]], width: u32, lively: u32, step: u32) -> Vec<[u8; BYTES]> {
    let mut news = scene(width, lively, step + 1);
    news.extend_from_slice(&whole[news.len()..]);
    news
}

/// Картинка номер `number`: у каждого номера она своя.
fn scene(width: u32, height: u32, number: u32) -> Vec<[u8; BYTES]> {
    // Дальние места той же бесконечной сцены ничем не похожи на ближние.
    let away = number * LARGEST_SPOT * 64;
    (0..height)
        .flat_map(|row| (0..width).map(move |column| scene_color(column, row + away)))
        .collect()
}

/// Самое крупное пятно и во сколько раз слабее каждое следующее, вдвое меньшее.
const LARGEST_SPOT: u32 = 256;
const FADING: f32 = 0.74;

/// Размах зерна матрицы, в кодах 8 бит.
const GRAIN: f32 = 5.0;

fn scene_color(column: u32, row: u32) -> [u8; BYTES] {
    let (mut light, mut tint) = (0.0, 0.0);
    let (mut spot, mut strength, mut whole) = (LARGEST_SPOT, 1.0, 0.0);
    while spot >= 2 {
        light += strength * spots(column, row, spot, 1);
        // Цвет в природе меняется плавнее света.
        if spot >= 8 {
            tint += strength * spots(column, row, spot, 2);
        }
        whole += strength;
        strength *= FADING;
        spot /= 2;
    }
    let (light, tint) = (light / whole, tint / whole - 0.4);
    let channel = |part: f32| ((light + part * tint) * 230.0 + 12.0).clamp(0.0, 255.0) as u8;
    [channel(0.6), channel(0.0), channel(-0.6), 255]
}

/// Плавные случайные пятна размера `spot`, числа от нуля до единицы.
fn spots(column: u32, row: u32, spot: u32, kind: u32) -> f32 {
    let smooth = |place: u32| {
        let share = (place % spot) as f32 / spot as f32;
        share * share * (3.0 - 2.0 * share)
    };
    let (x, y) = (column / spot, row / spot);
    let (across, down) = (smooth(column), smooth(row));
    let blend = |from: f32, to: f32, share: f32| from + (to - from) * share;
    let line = |y| {
        blend(
            chance(x, y, spot, kind),
            chance(x + 1, y, spot, kind),
            across,
        )
    };
    blend(line(y), line(y + 1), down)
}

/// Случайное, но всегда одно и то же число от нуля до единицы.
fn chance(x: u32, y: u32, spot: u32, kind: u32) -> f32 {
    let mut mixed = x
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(y.wrapping_mul(0x85EB_CA77))
        .wrapping_add(spot.wrapping_mul(0xC2B2_AE3D))
        .wrapping_add(kind.wrapping_mul(0x27D4_EB2F));
    mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x2C1B_3C6D);
    mixed = (mixed ^ (mixed >> 12)).wrapping_mul(0x297A_2D39);
    (mixed ^ (mixed >> 15)) as f32 / u32::MAX as f32
}

#[cfg(test)]
#[path = "trial_tests.rs"]
mod tests;
