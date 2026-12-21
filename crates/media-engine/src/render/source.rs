//! Исходная картинка слоя: кадр декодера или титр в виде текстур.
use super::passes::{EMPTY_SLOTS, Slots};
use crate::{
    decode::stream::Presentation,
    error::{EngineError, Result},
    gpu::{
        GpuContext,
        dma_buf::{SharedSurface, SurfaceAccess},
    },
    timeline::PixelSize,
};
use ffmpeg_next::{color, format::Pixel, frame, software::scaling};
use std::sync::Arc;

/// Больше точек на пиксель не берём: дальше растёт только цена.
const MAX_TAPS: f64 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transfer {
    Sdr,
    Pq,
    Hlg,
}

/// Как понимать числа в кадре.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ColorEncoding {
    /// Веса красного и синего в яркости; зелёный дополняет до единицы.
    red_weight: f64,
    blue_weight: f64,
    full_range: bool,
    transfer: Transfer,
    wide_gamut: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    /// Яркость и цветность отдельными плоскостями; число бит на отсчёт.
    Yuv {
        bits: u32,
    },
    Rgba,
}

/// Картинка в видеопамяти. Копия дешёвая: внутри счётчики ссылок.
#[derive(Clone)]
pub(super) struct SourcePicture {
    planes: Vec<wgpu::Texture>,
    /// Не даёт декодеру занять поверхность, пока её читает шейдер.
    surface: Option<Arc<SharedSurface>>,
    layout: Layout,
    encoding: ColorEncoding,
    presentation: Presentation,
    /// Видимый размер до поворота.
    visible: PixelSize,
    /// Размер текстуры вместе с невидимыми полями декодера.
    allocated: PixelSize,
}

impl SourcePicture {
    pub(super) fn from_frame(
        gpu: &GpuContext,
        frame: &frame::Video,
        presentation: Presentation,
    ) -> Result<Self> {
        let visible = PixelSize {
            width: frame.width(),
            height: frame.height(),
        };
        if frame.format() == Pixel::VAAPI {
            let surface = SharedSurface::import(gpu, frame, SurfaceAccess::Sample)?;
            let wide = surface
                .planes
                .first()
                .is_some_and(|plane| plane.format() == wgpu::TextureFormat::R16Unorm);
            return Ok(Self {
                planes: surface.planes.clone(),
                allocated: surface.allocated,
                surface: Some(Arc::new(surface)),
                layout: Layout::Yuv {
                    bits: if wide { 10 } else { 8 },
                },
                encoding: read_encoding(frame, frame.color_range() == color::Range::JPEG),
                presentation,
                visible,
            });
        }
        Self::upload(gpu, frame, presentation, visible)
    }

    /// Кадр, который декодировал процессор: один раз загружаем его в видеопамять.
    fn upload(
        gpu: &GpuContext,
        frame: &frame::Video,
        presentation: Presentation,
        visible: PixelSize,
    ) -> Result<Self> {
        let (target, layout) = upload_format(frame.format());
        let mut converted = frame::Video::empty();
        scaling::Context::get(
            frame.format(),
            visible.width,
            visible.height,
            target,
            visible.width,
            visible.height,
            scaling::Flags::BILINEAR | scaling::Flags::ACCURATE_RND,
        )
        .and_then(|mut scaler| scaler.run(frame, &mut converted))
        .map_err(|error| EngineError::filter("scale", error))?;
        let half = PixelSize {
            width: visible.width.div_ceil(2),
            height: visible.height.div_ceil(2),
        };
        use wgpu::TextureFormat as Format;
        let plane = |index: usize, size, format| {
            upload_plane(
                gpu,
                converted.data(index),
                converted.stride(index),
                size,
                format,
            )
        };
        let planes = match layout {
            Layout::Rgba => vec![plane(0, visible, Format::Rgba8Unorm)],
            Layout::Yuv { bits: 8 } => vec![
                plane(0, visible, Format::R8Unorm),
                plane(1, half, Format::Rg8Unorm),
            ],
            Layout::Yuv { .. } => vec![
                plane(0, visible, Format::R16Unorm),
                plane(1, half, Format::Rg16Unorm),
            ],
        };
        // Форматы YUVJ swscale сам приводит к обычному диапазону, остальные не трогает.
        let full_range =
            frame.color_range() == color::Range::JPEG && !is_jpeg_format(frame.format());
        Ok(Self {
            planes,
            surface: None,
            layout,
            encoding: read_encoding(frame, full_range),
            presentation,
            visible,
            allocated: visible,
        })
    }

    /// Готовая RGBA-картинка с обычной (не умноженной) альфой: титры и миниатюры.
    pub(super) fn from_rgba(gpu: &GpuContext, frame: &frame::Video) -> Self {
        let size = PixelSize {
            width: frame.width(),
            height: frame.height(),
        };
        Self {
            planes: vec![upload_plane(
                gpu,
                frame.data(0),
                frame.stride(0),
                size,
                wgpu::TextureFormat::Rgba8Unorm,
            )],
            surface: None,
            layout: Layout::Rgba,
            encoding: read_encoding(frame, true),
            presentation: Presentation {
                quarter_turns: 0,
                pixel_aspect: 1.0,
            },
            visible: size,
            allocated: size,
        }
    }

    /// Размер, в котором картинку видит зритель: с поворотом и формой пикселя.
    pub(super) fn display_size(&self) -> (f64, f64) {
        let width = f64::from(self.visible.width) * self.presentation.pixel_aspect;
        let height = f64::from(self.visible.height);
        if self.presentation.quarter_turns % 2 == 1 {
            (height, width)
        } else {
            (width, height)
        }
    }

    pub(super) fn inputs(&self) -> (&wgpu::Texture, Option<&wgpu::Texture>) {
        (&self.planes[0], self.planes.get(1))
    }

    /// Ссылка, которую надо держать до конца работы видеокарты.
    pub(super) fn surface(&self) -> Option<Arc<SharedSurface>> {
        self.surface.clone()
    }

    /// Параметры прохода проявки для картинки размера `output`.
    pub(super) fn develop_slots(&self, output: PixelSize) -> Slots {
        let mut slots = EMPTY_SLOTS;
        if let Layout::Yuv { bits } = self.layout {
            slots[..3].copy_from_slice(&yuv_to_rgb(self.encoding, bits));
        }
        slots[3] = [
            if self.layout == Layout::Rgba {
                1.0
            } else {
                0.0
            },
            match self.encoding.transfer {
                Transfer::Sdr => 0.0,
                Transfer::Pq => 1.0,
                Transfer::Hlg => 2.0,
            },
            if self.encoding.wide_gamut { 1.0 } else { 0.0 },
            f32::from(self.presentation.quarter_turns),
        ];
        slots[4] = [
            self.visible.width as f32 / self.allocated.width as f32,
            self.visible.height as f32 / self.allocated.height as f32,
            // Отсчёт цветности 4:2:0 стоит у левого пикселя пары, а не между ними.
            0.25 / self.allocated.width.div_ceil(2) as f32,
            0.0,
        ];
        let (width, height) = self.display_size();
        let taps = |source: f64, target: u32| {
            (source / f64::from(target.max(1)) / 2.0)
                .ceil()
                .clamp(1.0, MAX_TAPS) as f32
        };
        slots[5] = [
            taps(width, output.width),
            taps(height, output.height),
            1.0 / output.width.max(1) as f32,
            1.0 / output.height.max(1) as f32,
        ];
        slots
    }
}

fn is_jpeg_format(format: Pixel) -> bool {
    matches!(
        format,
        Pixel::YUVJ420P | Pixel::YUVJ422P | Pixel::YUVJ444P | Pixel::YUVJ440P | Pixel::YUVJ411P
    )
}

/// Формат загрузки: прозрачность и RGB сохраняем, у YUV бережём разрядность.
fn upload_format(format: Pixel) -> (Pixel, Layout) {
    // SAFETY: описание формата — статическая таблица FFmpeg; ноль для неизвестного формата.
    let description = unsafe { ffmpeg_next::ffi::av_pix_fmt_desc_get(format.into()).as_ref() };
    let Some(description) = description else {
        return (Pixel::RGBA, Layout::Rgba);
    };
    let has = |flag: i32| description.flags & flag as u64 != 0;
    let keep_rgb = has(ffmpeg_next::ffi::AV_PIX_FMT_FLAG_RGB)
        || has(ffmpeg_next::ffi::AV_PIX_FMT_FLAG_ALPHA)
        || has(ffmpeg_next::ffi::AV_PIX_FMT_FLAG_PAL);
    if keep_rgb {
        (Pixel::RGBA, Layout::Rgba)
    } else if description.comp[0].depth > 8 {
        (Pixel::P010LE, Layout::Yuv { bits: 10 })
    } else {
        (Pixel::NV12, Layout::Yuv { bits: 8 })
    }
}

fn read_encoding(frame: &frame::Video, full_range: bool) -> ColorEncoding {
    use color::{Primaries, Space, TransferCharacteristic as Curve};
    let (red_weight, blue_weight) = match frame.color_space() {
        Space::BT2020NCL | Space::BT2020CL => (0.2627, 0.0593),
        Space::BT470BG | Space::SMPTE170M => (0.299, 0.114),
        Space::BT709 => (0.2126, 0.0722),
        // Без пометки: HD снимают в BT.709, старое SD — в BT.601.
        _ if frame.height() >= 720 || frame.width() >= 1280 => (0.2126, 0.0722),
        _ => (0.299, 0.114),
    };
    ColorEncoding {
        red_weight,
        blue_weight,
        full_range,
        transfer: match frame.color_transfer_characteristic() {
            Curve::SMPTE2084 => Transfer::Pq,
            Curve::ARIB_STD_B67 => Transfer::Hlg,
            _ => Transfer::Sdr,
        },
        wide_gamut: frame.color_primaries() == Primaries::BT2020,
    }
}

/// Строки матрицы «отсчёты текстуры → RGB». Последнее число строки — сдвиг.
fn yuv_to_rgb(encoding: ColorEncoding, bits: u32) -> [[f32; 4]; 3] {
    let scale = f64::from(1u32 << (bits - 8));
    // В P010 десять бит лежат в старших разрядах 16-битного слова.
    let codes = if bits == 8 { 255.0 } else { 65535.0 / 64.0 };
    let (luma_offset, luma_span, chroma_span) = if encoding.full_range {
        let top = 256.0 * scale - 1.0;
        (0.0, top, top)
    } else {
        (16.0 * scale, 219.0 * scale, 224.0 * scale)
    };
    let luma_gain = codes / luma_span;
    let chroma_gain = codes / chroma_span;
    let luma_shift = -luma_offset / luma_span;
    let chroma_shift = -128.0 * scale / chroma_span;
    let red = encoding.red_weight;
    let blue = encoding.blue_weight;
    let green = 1.0 - red - blue;
    // Доли Cb и Cr в каждом цветовом канале.
    let rows = [
        (0.0, 2.0 * (1.0 - red)),
        (
            -2.0 * blue * (1.0 - blue) / green,
            -2.0 * red * (1.0 - red) / green,
        ),
        (2.0 * (1.0 - blue), 0.0),
    ];
    rows.map(|(cb, cr)| {
        [
            luma_gain as f32,
            (cb * chroma_gain) as f32,
            (cr * chroma_gain) as f32,
            (luma_shift + (cb + cr) * chroma_shift) as f32,
        ]
    })
}

fn upload_plane(
    gpu: &GpuContext,
    bytes: &[u8],
    stride: usize,
    size: PixelSize,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    let extent = wgpu::Extent3d {
        width: size.width,
        height: size.height,
        depth_or_array_layers: 1,
    };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("uploaded video plane"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        texture.as_image_copy(),
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(stride as u32),
            rows_per_image: None,
        },
        extent,
    );
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(rows: [[f32; 4]; 3], y: f32, cb: f32, cr: f32) -> [f32; 3] {
        rows.map(|row| row[0] * y + row[1] * cb + row[2] * cr + row[3])
    }

    #[test]
    fn limited_and_full_range_map_black_and_white_exactly() {
        for (bits, full_range) in [(8, false), (8, true), (10, false), (10, true)] {
            let encoding = ColorEncoding {
                red_weight: 0.2126,
                blue_weight: 0.0722,
                full_range,
                transfer: Transfer::Sdr,
                wide_gamut: false,
            };
            let rows = yuv_to_rgb(encoding, bits);
            let step = (1u32 << (bits - 8)) as f32;
            let codes = if bits == 8 { 255.0 } else { 65535.0 / 64.0 };
            let (black, white) = if full_range {
                (0.0, 256.0 * step - 1.0)
            } else {
                (16.0 * step, 235.0 * step)
            };
            let neutral = 128.0 * step / codes;
            for (luma, expected) in [(black, 0.0), (white, 1.0)] {
                for channel in apply(rows, luma / codes, neutral, neutral) {
                    assert!(
                        (channel - expected).abs() < 1e-4,
                        "{bits} {full_range} {channel}"
                    );
                }
            }
        }
    }
}
