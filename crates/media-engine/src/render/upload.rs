//! Кадр, который декодировал процессор: его плоскости уходят в видеопамять как есть, без
//! пересчёта. Поэтому 4:2:2, 4:4:4, 12 бит и прозрачность доходят до проявки целиком.
use crate::{
    error::{EngineError, Result},
    timeline::PixelSize,
};
use ffmpeg_next::{ffi, format::Pixel, frame, software::scaling};
use gpu::{Format, Gpu, Purpose, Texture};

/// Как отсчёты разложены по текстурам. Числа видит шейдер (`read_planes` в `common.wgsl`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// Яркость, затем обе цветности в одной текстуре: кадры видеокарты.
    Paired = 0,
    /// Яркость, Cb и Cr отдельно.
    Planar = 1,
    /// То же и непрозрачность.
    PlanarAlpha = 2,
    /// Готовые красный, зелёный, синий и непрозрачность.
    Rgba = 3,
}

/// Числа внутри отсчёта.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Samples {
    /// Сколько бит занимает значение.
    pub(super) depth: u32,
    /// Сколько пустых младших бит под ним: у P010 — шесть.
    pub(super) padding: u32,
}

impl Samples {
    pub(super) const EIGHT_BITS: Self = Self {
        depth: 8,
        padding: 0,
    };
    /// P010 видеокарты.
    pub(super) const TEN_BITS_ON_TOP: Self = Self {
        depth: 10,
        padding: 6,
    };

    /// Код, который шейдер видит как единицу.
    pub(super) fn codes_in_one(self) -> f64 {
        if self.depth <= 8 {
            255.0
        } else {
            65535.0 / f64::from(1u32 << self.padding)
        }
    }

    pub(super) fn top_code(self) -> f64 {
        f64::from((1u32 << self.depth) - 1)
    }
}

/// Кадр в видеопамяти.
pub(super) struct Uploaded {
    pub(super) planes: Vec<Texture>,
    pub(super) layout: Layout,
    pub(super) samples: Samples,
    /// Сколько точек по ширине приходится на один отсчёт цветности.
    pub(super) chroma_step: u32,
}

/// Во сколько раз цветность мельче яркости.
#[derive(Clone, Copy)]
pub(super) struct ChromaStep {
    pub(super) across: u32,
    down: u32,
}

pub(super) struct Planes {
    pub(super) layout: Layout,
    pub(super) samples: Samples,
    pub(super) chroma: ChromaStep,
}

/// Как прочесть кадр, который уже лежит в видеопамяти.
pub(super) fn shared_planes(format: Pixel) -> Result<Planes> {
    let paired = |samples| Planes {
        layout: Layout::Paired,
        samples,
        chroma: ChromaStep { across: 2, down: 2 },
    };
    match format {
        Pixel::NV12 => Some(paired(Samples::EIGHT_BITS)),
        Pixel::P010LE => Some(paired(Samples::TEN_BITS_ON_TOP)),
        _ => planes_of(format),
    }
    .ok_or_else(|| EngineError::Gpu(format!("формат {format:?} не читается из видеопамяти").into()))
}

pub(super) fn upload(gpu: &Gpu, frame: &frame::Video) -> Result<Uploaded> {
    if is_bottom_up(frame) {
        return upload(gpu, &top_down(frame)?);
    }
    if let Some(planes) = planes_of(frame.format()) {
        return upload_planes(gpu, frame, &planes);
    }
    let target = convenient(frame.format());
    let mut converted = frame::Video::empty();
    scaling::Context::get(
        frame.format(),
        frame.width(),
        frame.height(),
        target,
        frame.width(),
        frame.height(),
        scaling::Flags::BILINEAR | scaling::Flags::ACCURATE_RND,
    )
    .and_then(|mut scaler| scaler.run(frame, &mut converted))
    .map_err(|error| EngineError::filter("scale", error))?;
    let planes = planes_of(target)
        .ok_or_else(|| EngineError::Gpu(format!("формат {target:?} нельзя загрузить").into()))?;
    upload_planes(gpu, &converted, &planes)
}

/// Начинается ли кадр с нижней строки: шаг строк у него отрицательный. Так отдают кадры AMV, часть H.263 и несжатые AVI.
fn is_bottom_up(frame: &frame::Video) -> bool {
    // SAFETY: кадр жив, читаются одни числа.
    let strides = unsafe { (*frame.as_ptr()).linesize };
    strides.iter().any(|stride| *stride < 0)
}

/// Тот же кадр с верхней строки: видеокарте строки отдают подряд, а обёртка FFmpeg считает шаг положительным и прочла бы чужую память.
fn top_down(frame: &frame::Video) -> Result<frame::Video> {
    let mut turned = frame::Video::new(frame.format(), frame.width(), frame.height());
    // SAFETY: оба кадра живы, формат и размер одни; копирование по контракту FFmpeg понимает шаг любого знака.
    let status = unsafe { ffi::av_frame_copy(turned.as_mut_ptr(), frame.as_ptr()) };
    if status < 0 {
        let error = ffmpeg_next::Error::from(status);
        return Err(EngineError::filter("copy", error));
    }
    Ok(turned)
}

/// Описание формата FFmpeg.
fn descriptor(format: Pixel) -> Option<&'static ffi::AVPixFmtDescriptor> {
    // SAFETY: описание — статическая таблица FFmpeg; ноль для неизвестного формата.
    unsafe { ffi::av_pix_fmt_desc_get(format.into()).as_ref() }
}

fn has(descriptor: &ffi::AVPixFmtDescriptor, flag: i32) -> bool {
    descriptor.flags & flag as u64 != 0
}

/// Как прочесть формат без пересчёта. `None` — сначала его надо переложить.
fn planes_of(format: Pixel) -> Option<Planes> {
    let whole = ChromaStep { across: 1, down: 1 };
    match format {
        Pixel::RGBA => {
            return Some(Planes {
                layout: Layout::Rgba,
                samples: Samples::EIGHT_BITS,
                chroma: whole,
            });
        }
        Pixel::RGBA64LE => {
            return Some(Planes {
                layout: Layout::Rgba,
                samples: Samples {
                    depth: 16,
                    padding: 0,
                },
                chroma: whole,
            });
        }
        _ => {}
    }
    let description = descriptor(format)?;
    let unreadable = [
        ffi::AV_PIX_FMT_FLAG_RGB,
        ffi::AV_PIX_FMT_FLAG_BE,
        ffi::AV_PIX_FMT_FLAG_FLOAT,
        ffi::AV_PIX_FMT_FLAG_PAL,
        ffi::AV_PIX_FMT_FLAG_HWACCEL,
        ffi::AV_PIX_FMT_FLAG_BAYER,
    ];
    if unreadable.into_iter().any(|flag| has(description, flag)) {
        return None;
    }
    let components = description.comp.get(..description.nb_components.into())?;
    let layout = match components.len() {
        3 => Layout::Planar,
        4 => Layout::PlanarAlpha,
        _ => return None,
    };
    let first = components.first()?;
    let bytes = if first.depth > 8 { 2 } else { 1 };
    // Каждая величина в своей плоскости, подряд и одинаково.
    let separate = components.iter().enumerate().all(|(index, component)| {
        component.plane == index as i32
            && component.step == bytes
            && component.offset == 0
            && (component.depth, component.shift) == (first.depth, first.shift)
    });
    separate.then_some(Planes {
        layout,
        samples: Samples {
            depth: first.depth as u32,
            padding: first.shift as u32,
        },
        chroma: ChromaStep {
            across: 1 << description.log2_chroma_w,
            down: 1 << description.log2_chroma_h,
        },
    })
}

/// Во что переложить редкий формат, чтобы ничего не потерять.
fn convenient(format: Pixel) -> Pixel {
    let Some(description) = descriptor(format) else {
        return Pixel::RGBA;
    };
    let deep = description.comp[0].depth > 8;
    let keep_rgb = [
        ffi::AV_PIX_FMT_FLAG_RGB,
        ffi::AV_PIX_FMT_FLAG_ALPHA,
        ffi::AV_PIX_FMT_FLAG_PAL,
    ];
    match (
        keep_rgb.into_iter().any(|flag| has(description, flag)),
        deep,
    ) {
        (true, true) => Pixel::RGBA64LE,
        (true, false) => Pixel::RGBA,
        (false, true) => Pixel::YUV444P16LE,
        (false, false) => Pixel::YUV444P,
    }
}

fn upload_planes(gpu: &Gpu, frame: &frame::Video, planes: &Planes) -> Result<Uploaded> {
    let whole = PixelSize {
        width: frame.width(),
        height: frame.height(),
    };
    let chroma = PixelSize {
        width: whole.width.div_ceil(planes.chroma.across),
        height: whole.height.div_ceil(planes.chroma.down),
    };
    let deep = planes.samples.depth > 8;
    let single = if deep { Format::R16 } else { Format::R8 };
    let textures: &[(PixelSize, Format)] = match planes.layout {
        Layout::Rgba if deep => &[(whole, Format::Rgba16)],
        Layout::Rgba => &[(whole, Format::Rgba8)],
        Layout::Planar => &[(whole, single), (chroma, single), (chroma, single)],
        Layout::PlanarAlpha => &[
            (whole, single),
            (chroma, single),
            (chroma, single),
            (whole, single),
        ],
        Layout::Paired => {
            let pair = if deep { Format::Rg16 } else { Format::Rg8 };
            &[(whole, single), (chroma, pair)]
        }
    };
    let textures = textures
        .iter()
        .enumerate()
        .map(|(index, (size, format))| {
            Ok(gpu.upload_texture(
                Purpose::Source,
                (*size).into(),
                *format,
                frame.data(index),
                frame.stride(index),
            )?)
        })
        .collect::<Result<_>>()?;
    Ok(Uploaded {
        planes: textures,
        layout: planes.layout,
        samples: planes.samples,
        chroma_step: planes.chroma.across,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_formats_are_read_without_losses() {
        let cases = [
            (Pixel::YUV420P, Layout::Planar, 8, (2, 2)),
            (Pixel::YUV422P10LE, Layout::Planar, 10, (2, 1)),
            (Pixel::YUV444P12LE, Layout::Planar, 12, (1, 1)),
            (Pixel::YUVA444P12LE, Layout::PlanarAlpha, 12, (1, 1)),
            (Pixel::RGBA64LE, Layout::Rgba, 16, (1, 1)),
        ];
        for (format, layout, depth, (across, down)) in cases {
            let planes = planes_of(format).unwrap_or_else(|| panic!("{format:?}"));
            assert_eq!(planes.layout, layout, "{format:?}");
            assert_eq!(planes.samples.depth, depth, "{format:?}");
            assert_eq!((planes.chroma.across, planes.chroma.down), (across, down));
        }
    }

    /// Кадр, у которого первой в памяти лежит нижняя строка, ложится в видеопамять верхом вверх.
    #[test]
    fn a_bottom_up_frame_is_turned() {
        const SIDE: u32 = 16;
        let mut frame = frame::Video::new(Pixel::YUV420P, SIDE, SIDE);
        for plane in 0..3 {
            let stride = frame.stride(plane);
            for (row, line) in frame.data_mut(plane).chunks_mut(stride).enumerate() {
                line.fill(row as u8);
            }
            let rows = frame.plane_height(plane) as usize;
            // SAFETY: указатель встаёт на последнюю строку той же плоскости, а шаг ведёт от неё назад.
            unsafe {
                let raw = frame.as_mut_ptr();
                (*raw).data[plane] = (*raw).data[plane].add(stride * (rows - 1));
                (*raw).linesize[plane] = -(*raw).linesize[plane];
            }
        }
        let gpu = crate::test_support::gpu();
        let uploaded = upload(&gpu, &frame).unwrap();
        for (texture, rows) in uploaded.planes.iter().zip([16, 8, 8]) {
            let read = gpu.read_texture(texture).unwrap();
            let seen = read.bytes.chunks(read.size.width as usize);
            let wanted = (0..rows).rev();
            assert!(seen.map(|line| line[0]).eq(wanted), "{rows}");
        }
    }

    #[test]
    fn rare_formats_keep_their_depth_and_transparency() {
        let cases = [
            (Pixel::GBRP12LE, Pixel::RGBA64LE),
            (Pixel::RGB24, Pixel::RGBA),
            (Pixel::PAL8, Pixel::RGBA),
            (Pixel::YUYV422, Pixel::YUV444P),
            (Pixel::GRAY10LE, Pixel::YUV444P16LE),
        ];
        for (format, expected) in cases {
            assert!(planes_of(format).is_none(), "{format:?}");
            assert_eq!(convenient(format), expected, "{format:?}");
            assert!(planes_of(expected).is_some());
        }
    }
}
