//! Общая оснастка тестов: видеокарта, сгенерированные файлы и чтение готовых пикселей.
//! Чтение видеопамяти процессором существует только здесь; рабочий код его не делает.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use crate::effect_cost::EffectCost;
pub use crate::ff::video_block::{
    VideoBlock,
    stand::{has_opened as has_opened_video, of_folder as video_block_of},
};
use crate::{
    render::RenderedFrame,
    time::{FrameRate, MediaRange, MediaTime},
    timeline::*,
    transcript::{Spoken, SpokenWord},
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

pub const CANVAS: PixelSize = PixelSize {
    width: 640,
    height: 360,
};

/// Проверке было нечем проверить (нет шрифта, устройства): строка идёт прямо в поток ошибок, мимо захвата libtest, и
/// прогон `cargo xtask check` собирает такие в список «НЕ ПРОВЕРЕНО», а не считает пройденными.
pub fn not_checked(why: &str) {
    std::io::Write::write_fmt(
        &mut std::io::stderr(),
        format_args!("НЕ ПРОВЕРЕНО: {why}\n"),
    )
    .expect("поток ошибок открыт");
}

/// Видеокарта проверок. Нарушения правил Vulkan ищет строгая проверка; для замеров скорости
/// её выключает `FASTICREATOR_GPU_CHECK=0`.
pub fn gpu() -> gpu::Gpu {
    static GPU: OnceLock<gpu::Gpu> = OnceLock::new();
    GPU.get_or_init(own_gpu).clone()
}

/// Видеокарта, которую не делят с другими проверками: по ней можно считать, сколько она отдала процессору.
pub fn own_gpu() -> gpu::Gpu {
    let validation = match std::env::var_os(gpu::Validation::VARIABLE) {
        Some(_) => gpu::Validation::from_environment(),
        None => gpu::Validation::Strict,
    };
    gpu::Gpu::headless(validation)
        .expect("для тестов движка нужны видеокарта и vulkan-validation-layers")
}

/// Сколько помещается в трубу.
#[cfg(unix)]
const PIPE: usize = 64 << 10;

/// Файл, который диск отдаёт по капле: труба, а в неё пишут по нулю в миллисекунду. Формата в нулях нет, и ищет его FFmpeg целый мегабайт: без отмены
/// это четверть часа.
#[cfg(unix)]
pub struct SlowFile {
    folder: PathBuf,
    is_over: Arc<AtomicBool>,
    /// Начало файла уже забрали: читатель в нём увяз.
    is_read: Arc<AtomicBool>,
    writer: Option<std::thread::JoinHandle<()>>,
}

#[cfg(unix)]
impl SlowFile {
    pub fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("fcut-slow-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("slow.ts");
        let made = Command::new("mkfifo").arg(&path).status();
        assert!(made.unwrap().success());
        let is_over = Arc::<AtomicBool>::default();
        let should_leave = Arc::clone(&is_over);
        // Открытая и на чтение, труба не ждёт читателя и без него не рвётся.
        let pipe = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path);
        let mut pipe = pipe.unwrap();
        let is_read = Arc::<AtomicBool>::default();
        let has_read = Arc::clone(&is_read);
        let writer = std::thread::spawn(move || {
            // Больше, чем в трубу влезет: дописать это можно, только когда кто-то читает.
            drop(pipe.write_all(&[0; PIPE * 2]));
            has_read.store(true, Ordering::Release);
            while !should_leave.load(Ordering::Relaxed) && pipe.write_all(&[0]).is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        });
        Self {
            folder,
            is_over,
            is_read,
            writer: Some(writer),
        }
    }

    pub fn path(&self) -> PathBuf {
        self.folder.join("slow.ts")
    }

    /// Ждёт, пока файл откроют и увязнут в нём.
    pub fn wait_for_reader(&self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !self.is_read.load(Ordering::Acquire) {
            assert!(std::time::Instant::now() < deadline, "файл так и не читают");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

#[cfg(unix)]
impl Drop for SlowFile {
    /// Писавший ушёл — читающий, если он ещё ждёт, видит конец файла.
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
        use std::os::unix::fs::OpenOptionsExt as _;
        // Читателя уже нет, а писавший может стоять у полной трубы.
        let nonblocking = rustix::fs::OFlags::NONBLOCK.bits();
        let pipe = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(nonblocking.cast_signed())
            .open(self.path());
        let mut pipe = pipe.unwrap();
        while self.writer.as_ref().is_some_and(|own| !own.is_finished()) {
            drop(std::io::Read::read(&mut pipe, &mut [0; 4 << 10]));
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        drop(self.writer.take().map(std::thread::JoinHandle::join));
        drop(std::fs::remove_dir_all(&self.folder));
    }
}

/// Создаёт файл командой `ffmpeg`. Готовый файл лежит в `target` и служит следующим
/// прогонам; при смене команды меняется и имя.
pub fn media(name: &str, arguments: &str) -> PathBuf {
    static CREATION: Mutex<()> = Mutex::new(());
    let mut hasher = DefaultHasher::new();
    arguments.hash(&mut hasher);
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-media");
    let path = folder.join(format!("{:016x}-{name}", hasher.finish()));
    // Паника другого теста под замком не портит файлы: имя появляется только целиком готовым.
    let _guard = CREATION
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !path.exists() {
        std::fs::create_dir_all(&folder).unwrap();
        let unfinished = folder.join(format!("{}-{name}", std::process::id()));
        let output = Command::new("ffmpeg")
            .args(["-v", "error", "-y"])
            .args(arguments.split_whitespace())
            .arg(&unfinished)
            .output()
            .expect("для тестов нужна программа ffmpeg");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::rename(&unfinished, &path).unwrap();
    }
    path
}

/// Кладёт на место файла другой, как это делает сохранение: имя прежнее, содержимое новое.
pub fn replace_file(target: &Path, with: &Path) {
    let draft = target.with_extension("draft");
    std::fs::copy(with, &draft).unwrap();
    std::fs::rename(draft, target).unwrap();
}

/// Одноцветная картинка размером с кадр теста.
pub fn solid(color: &str) -> PathBuf {
    let name = format!("solid-{color}.png");
    media(
        &name,
        &format!("-f lavfi -i color=0x{color}:s=640x360,format=rgb24 -frames:v 1"),
    )
}

/// Четыре цветных четверти: по ним видны поворот, отражение и кадрирование.
/// Красная слева вверху, зелёная справа вверху, синяя слева внизу, белая справа внизу.
pub fn quadrants() -> PathBuf {
    media(
        "quadrants.mp4",
        "-f lavfi -i color=red:s=640x360:r=30:d=2,\
drawbox=x=320:y=0:w=320:h=180:color=lime:t=fill,\
drawbox=x=0:y=180:w=320:h=180:color=blue:t=fill,\
drawbox=x=320:y=180:w=320:h=180:color=white:t=fill,\
scale=out_color_matrix=bt709:out_range=tv,format=yuv420p \
-c:v libx264 -crf 4 -colorspace bt709 -color_primaries bt709 -color_trc bt709 -color_range tv",
    )
}

/// Ожидаемый серый цвет кадра `index` файла [`counter`]. Соседние кадры отличаются
/// сильно, поэтому сжатие не мешает узнать номер.
pub fn counter_gray(index: u32) -> f64 {
    f64::from(index * 37 % 219) * 255.0 / 219.0
}

/// По яркости кадра видно его номер, см. [`counter_gray`].
pub fn counter() -> PathBuf {
    media(
        "counter.mp4",
        "-f lavfi -i color=black:s=640x360:r=30:d=6,format=yuv420p,geq=lum=16+mod(N*37\\,219):cb=128:cr=128 \
-c:v libx264 -crf 1 -g 45 -bf 2 -color_range tv -colorspace bt709",
    )
}

#[derive(Clone, Debug)]
pub struct FixedStyle(pub VisualStyle, pub f32);

impl StyleSource for FixedStyle {
    fn visual_at(&self, _at: Moment<'_>) -> VisualStyle {
        self.0
    }
    fn gain_at(&self, _at: MediaTime) -> f32 {
        self.1
    }
}

pub fn seconds(value: f64) -> MediaTime {
    MediaTime::from_secs_f64(value)
}

pub fn range(start: f64, end: f64) -> MediaRange {
    MediaRange::new(seconds(start), seconds(end))
}

pub fn segment(path: PathBuf, start: f64) -> MediaSegment {
    MediaSegment::new(Material::File(path), seconds(start))
}

/// Целая постоянная скорость; отрицательная — назад, ноль — стоп-кадр.
pub fn steady(times: i64) -> Pace {
    Pace::Steady(PlaybackSpeed {
        numerator: times,
        denominator: 1,
    })
}

pub fn clip(id: u64, content: VisualContent, style: VisualStyle) -> VisualClip {
    VisualClip {
        id,
        range: range(0.0, 2.0),
        content,
        style: Arc::new(FixedStyle(style, 1.0)),
        effects: Effects::default(),
        masks: Effects::default(),
        veil: None,
        matte: None,
        pins: None,
        fall: None,
        copies: None,
        steady: Default::default(),
        blend: BlendMode::Normal,
        shutter: None,
        reckoning: None,
    }
}

/// Звук из `path` как есть: место `start`–`end`, чтение с `source_start`.
pub fn audio_clip(id: u64, path: PathBuf, start: f64, end: f64, source_start: f64) -> AudioClip {
    AudioClip {
        id,
        height: 0,
        range: range(start, end),
        tail: MediaTime::ZERO,
        segment: segment(path, source_start),
        style: Arc::new(FixedStyle(VisualStyle::default(), 1.0)),
        effects: Effects::default(),
        fade_in: MediaTime::ZERO,
        fade_out: MediaTime::ZERO,
        cleaning: None,
    }
}

pub fn timeline(tracks: Vec<Vec<VisualClip>>) -> Timeline {
    Timeline {
        canvas: CANVAS,
        material_frame: CANVAS,
        frame_rate: FrameRate {
            numerator: 30,
            denominator: 1,
        },
        audio: AudioFormat {
            sample_rate: 48_000,
            channels: 2,
        },
        after_end: AfterEnd::Empty,
        duration: seconds(6.0),
        felt_tracks: Vec::new(),
        visual_tracks: tracks
            .into_iter()
            .map(|clips| VisualTrack {
                clips,
                ..VisualTrack::default()
            })
            .collect(),
        audio_tracks: Vec::new(),
        master: MasterOutput::default(),
        audio_clips: Vec::new(),
        audio_layers: Vec::new(),
        contents: Default::default(),
        echoes: Vec::new(),
    }
}

/// Насколько картинки похожи, в децибелах.
pub fn likeness(one: &Pixels, other: &Pixels) -> f64 {
    let (one, other) = (one.tight(), other.tight());
    let pairs = one.iter().zip(&other);
    let missed: f64 = pairs
        .map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2))
        .sum();
    10.0 * (255.0f64.powi(2) * one.len() as f64 / missed.max(1.0)).log10()
}

/// Пиксели готового кадра, прочитанные из видеопамяти.
pub struct Pixels {
    bytes: Vec<u8>,
    size: PixelSize,
    stride: usize,
}

/// Байты за концом строки картинке не принадлежат.
impl PartialEq for Pixels {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size && self.tight() == other.tight()
    }
}

impl Pixels {
    /// Цвет в точке, заданной долями ширины и высоты.
    pub fn at(&self, x: f64, y: f64) -> [u8; 3] {
        let column = (x * f64::from(self.size.width)) as usize;
        let row = (y * f64::from(self.size.height)) as usize;
        let offset = row * self.stride + column * 4;
        self.bytes[offset..offset + 3].try_into().unwrap()
    }

    /// Все пиксели подряд, без пропусков между строками.
    pub fn tight(&self) -> Vec<u8> {
        self.bytes
            .chunks(self.stride)
            .flat_map(|row| &row[..self.size.width as usize * 4])
            .copied()
            .collect()
    }

    /// Сколько пикселей почти точно совпадает с цветом.
    pub fn count(&self, color: [u8; 3]) -> usize {
        self.bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| {
                pixel
                    .iter()
                    .zip(color)
                    .all(|(left, right)| left.abs_diff(right) < 8)
            })
            .count()
    }

    pub fn brightest(&self) -> u8 {
        self.bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[..3].iter().copied().max().unwrap_or(0))
            .max()
            .unwrap_or(0)
    }
}

/// Ждёт, пока видеокарта закончит всё отправленное.
pub fn finish_gpu_work() {
    gpu().wait_idle(std::time::Duration::from_secs(20)).unwrap();
}

pub fn read_pixels(frame: &RenderedFrame) -> Pixels {
    read_texture(&frame.texture)
}

pub fn read_texture(texture: &gpu::Texture) -> Pixels {
    let gpu = gpu();
    let rows = gpu.read_texture(texture).unwrap();
    // Картинка бывает верной и при нарушенных правилах: на другой видеокарте она сломается.
    assert_eq!(gpu.complaints(), Vec::<String>::new());
    Pixels {
        bytes: rows.bytes,
        size: PixelSize {
            width: rows.size.width,
            height: rows.size.height,
        },
        stride: rows.size.width as usize * 4,
    }
}

#[track_caller]
pub fn assert_color(actual: [u8; 3], expected: [u8; 3]) {
    const TOLERANCE: u8 = 6;
    let close = actual
        .iter()
        .zip(expected)
        .all(|(left, right)| left.abs_diff(right) <= TOLERANCE);
    assert!(close, "цвет {actual:?} вместо {expected:?}");
}

/// Кладёт в `folder` крошечную модель речи. Слова у неё бессмысленные, но путь тот же, что у
/// настоящей, и считается она мгновенно.
pub fn tiny_speech_model(folder: &Path) {
    let files: [&[u8]; 3] = [
        include_bytes!("../../neural/models/speech/reference.safetensors"),
        include_bytes!("../../neural/models/speech/words.json"),
        include_bytes!("../../neural/models/speech/rules.json"),
    ];
    std::fs::create_dir_all(folder).unwrap();
    for (name, bytes) in neural::speech::FILES.iter().zip(files) {
        std::fs::write(folder.join(name), bytes).unwrap();
    }
}

/// То же для модели, которая находит слова.
pub fn tiny_timing_model(folder: &Path) {
    let files: [&[u8]; 2] = [
        include_bytes!("../../neural/models/timing/reference.safetensors"),
        include_bytes!("../../neural/models/timing/letters.json"),
    ];
    std::fs::create_dir_all(folder).unwrap();
    for (name, bytes) in neural::timing::FILES.iter().zip(files) {
        std::fs::write(folder.join(name), bytes).unwrap();
    }
}

/// То же для модели, которая держит предмет: видит она что попало, но весь путь проходит.
pub fn tiny_follow_model(folder: &Path) {
    let weights = include_bytes!("../../neural/models/follow/reference.safetensors");
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join(neural::follow::FILES[0]), weights).unwrap();
}

/// Услышанная фраза, слова которой делят её время поровну.
pub fn spoken(text: &str, start: f64, length: f64) -> Spoken {
    let words: Vec<&str> = text.split_whitespace().collect();
    let share = length / words.len().max(1) as f64;
    let words = words.into_iter().enumerate().map(|(place, word)| {
        // Слово — часть того же текста, поэтому его место видно по адресу.
        let from = word.as_ptr().addr() - text.as_ptr().addr();
        SpokenWord {
            start: seconds(start + share * place as f64),
            end: seconds(start + share * (place + 1) as f64),
            text: from..from + word.len(),
        }
    });
    Spoken {
        start: seconds(start),
        end: seconds(start + length),
        text: text.to_owned(),
        language: "ru".into(),
        is_doubtful: false,
        words: Some(words.collect()),
        hums: Some(Vec::new()),
    }
}

/// Встроенный эффект с ручками, как их ставят в инспекторе: проценты, пиксели, градусы.
pub fn effect(name: &str, knobs: &[(&str, f32)]) -> VideoEffect {
    VideoEffect::Catalog {
        settings: tuned(name, knobs),
        cost: EffectCost::BUILT_IN,
        head_start: MediaTime::ZERO,
        past: None,
    }
}

/// Встроенный переход на склейке клипов `1` и `2`.
pub fn transition(name: &str, knobs: &[(&str, f32)], range: MediaRange) -> Transition {
    Transition {
        sides: Sides::Both {
            outgoing: 1,
            incoming: 2,
        },
        range,
        settings: tuned(name, knobs),
        cost: EffectCost::BUILT_IN,
    }
}

pub fn tuned(name: &str, knobs: &[(&str, f32)]) -> effect_catalog::Settings {
    let id = |name: &str| property::Id::new(name).unwrap();
    let known = effect_catalog::built_in::effect(id(name)).unwrap();
    let factory = effect_catalog::Settings::new(Arc::clone(known));
    knobs.iter().fold(factory, |settings, (name, value)| {
        settings.with_value(id(name), &(*value).into()).unwrap()
    })
}
