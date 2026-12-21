//! Общая оснастка тестов: видеокарта, сгенерированные файлы и чтение готовых пикселей.
//! Чтение видеопамяти процессором существует только здесь; рабочий код его не делает.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use crate::{
    gpu::{GpuContext, required_features},
    render::RenderedFrame,
    time::{FrameRate, MediaRange, MediaTime},
    timeline::*,
};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, OnceLock},
};

pub const CANVAS: PixelSize = PixelSize {
    width: 640,
    height: 360,
};

pub fn gpu() -> GpuContext {
    static GPU: OnceLock<GpuContext> = OnceLock::new();
    GPU.get_or_init(|| {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
            .expect("для тестов движка нужна видеокарта");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: required_features(),
            ..Default::default()
        }))
        .expect("видеокарта должна уметь общую память с декодером");
        GpuContext::new(device, queue)
    })
    .clone()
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
    fn visual_at(&self, _at: MediaTime) -> VisualStyle {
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
    MediaSegment {
        path,
        source_start: seconds(start),
        speed: PlaybackSpeed::NORMAL,
    }
}

pub fn clip(id: u64, content: VisualContent, style: VisualStyle) -> VisualClip {
    VisualClip {
        id,
        range: range(0.0, 2.0),
        content,
        style: Arc::new(FixedStyle(style, 1.0)),
        effects: Vec::new(),
    }
}

pub fn timeline(tracks: Vec<Vec<VisualClip>>) -> Timeline {
    Timeline {
        canvas: CANVAS,
        frame_rate: FrameRate {
            numerator: 30,
            denominator: 1,
        },
        audio: AudioFormat {
            sample_rate: 48_000,
            channels: 2,
        },
        duration: seconds(6.0),
        visual_tracks: tracks
            .into_iter()
            .map(|clips| VisualTrack {
                clips,
                transitions: Vec::new(),
            })
            .collect(),
        audio_clips: Vec::new(),
    }
}

/// Пиксели готового кадра, прочитанные из видеопамяти.
pub struct Pixels {
    bytes: Vec<u8>,
    size: PixelSize,
    stride: usize,
}

impl Pixels {
    /// Цвет в точке, заданной долями ширины и высоты.
    pub fn at(&self, x: f64, y: f64) -> [u8; 3] {
        let column = (x * f64::from(self.size.width)) as usize;
        let row = (y * f64::from(self.size.height)) as usize;
        let offset = row * self.stride + column * 4;
        self.bytes[offset..offset + 3].try_into().unwrap()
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

pub fn read_pixels(frame: &RenderedFrame) -> Pixels {
    read_texture(&frame.texture)
}

pub fn read_texture(texture: &wgpu::Texture) -> Pixels {
    let size = PixelSize {
        width: texture.width(),
        height: texture.height(),
    };
    let gpu = gpu();
    let stride = (size.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test readback"),
        size: u64::from(stride * size.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, |result| result.unwrap());
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    Pixels {
        bytes,
        size,
        stride: stride as usize,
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
