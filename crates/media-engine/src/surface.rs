//! Поверхности FFmpeg в общей видеопамяти. Пиксели не копируются: декодер, кодер и шейдеры
//! видят одну и ту же память через дескриптор DMA-BUF.
use crate::{
    error::{EngineError, Result},
    timeline::PixelSize,
};
use ffmpeg_next::{Error, ffi::*, frame};
use gpu::{Format, Gpu, SharedPlane, SharedUse, Texture};
use std::os::fd::BorrowedFd;

/// Поверхность FFmpeg, видимая как наши текстуры: яркость и цветность отдельно.
/// Пока значение живо, FFmpeg не отдаст поверхность под другой кадр.
pub(crate) struct SharedSurface {
    pub(crate) planes: Vec<Texture>,
    /// Полный размер поверхности: декодер округляет его вверх, видимый кадр может быть меньше.
    pub(crate) allocated: PixelSize,
    /// Держит экспорт поверхности и сам исходный кадр.
    _mapping: frame::Video,
}

// SAFETY: после импорта кадр только хранится и освобождается; счётчики FFmpeg атомарны.
unsafe impl Send for SharedSurface {}
// SAFETY: через общую ссылку доступны только текстуры, они сами потокобезопасны.
unsafe impl Sync for SharedSurface {}

fn gpu_error(stage: &str, reason: impl std::fmt::Display) -> EngineError {
    EngineError::Gpu(format!("{stage}: {reason}"))
}

/// Код формата DRM из четырёх символов.
const fn fourcc(code: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*code)
}

fn plane_format(drm_format: u32) -> Option<Format> {
    const R8: u32 = fourcc(b"R8  ");
    const GR88: u32 = fourcc(b"GR88");
    const R16: u32 = fourcc(b"R16 ");
    const GR1616: u32 = fourcc(b"GR32");
    match drm_format {
        R8 => Some(Format::R8),
        GR88 => Some(Format::Rg8),
        R16 => Some(Format::R16),
        GR1616 => Some(Format::Rg16),
        _ => None,
    }
}

impl SharedSurface {
    /// Открывает кадр VAAPI для шейдеров. FFmpeg перед экспортом дожидается конца декодирования.
    pub(crate) fn import(gpu: &Gpu, surface: &frame::Video, usage: SharedUse) -> Result<Self> {
        let mut mapping = frame::Video::empty();
        let flags = match usage {
            SharedUse::Sample => AV_HWFRAME_MAP_READ,
            SharedUse::Render => AV_HWFRAME_MAP_WRITE,
        };
        // SAFETY: целевой кадр пуст, исходный жив; экспорт хранит ссылку на исходный.
        let status = unsafe {
            (*mapping.as_mut_ptr()).format = AVPixelFormat::AV_PIX_FMT_DRM_PRIME as i32;
            av_hwframe_map(mapping.as_mut_ptr(), surface.as_ptr(), flags as i32)
        };
        if status < 0 {
            return Err(gpu_error("экспорт кадра", Error::from(status)));
        }
        // SAFETY: для DRM_PRIME первый указатель данных — описание поверхности,
        // живое вместе с кадром.
        let description = unsafe { &*(*mapping.as_ptr()).data[0].cast::<AVDRMFrameDescriptor>() };
        let allocated = allocated_size(surface);
        let layer_count = description.nb_layers as usize;
        let mut planes = Vec::with_capacity(layer_count);
        for (index, layer) in description.layers[..layer_count].iter().enumerate() {
            let format = plane_format(layer.format).ok_or_else(|| {
                gpu_error(
                    "импорт кадра",
                    format!("неизвестный формат {:#x}", layer.format),
                )
            })?;
            // Цветность в 4:2:0 вдвое меньше яркости по обеим сторонам.
            let divisor = if index == 0 { 1 } else { 2 };
            let plane = layer.planes[0];
            let object = description.objects[plane.object_index as usize];
            // SAFETY: дескриптор жив, пока жив экспорт кадра.
            let fd = unsafe { BorrowedFd::borrow_raw(object.fd) };
            planes.push(gpu.import_plane(
                &SharedPlane {
                    fd,
                    modifier: object.format_modifier,
                    offset: plane.offset as u64,
                    pitch: plane.pitch as u64,
                    format,
                    size: gpu::Size::new(
                        allocated.width.div_ceil(divisor),
                        allocated.height.div_ceil(divisor),
                    ),
                },
                usage,
            )?);
        }
        Ok(Self {
            planes,
            allocated,
            _mapping: mapping,
        })
    }
}

/// Vulkan обязан видеть поверхность в том размере, в котором её создал драйвер видео.
fn allocated_size(surface: &frame::Video) -> PixelSize {
    // SAFETY: у аппаратного кадра контекст кадров живёт вместе с самим кадром.
    unsafe {
        let context = (*surface.as_ptr()).hw_frames_ctx;
        if context.is_null() {
            return PixelSize {
                width: surface.width(),
                height: surface.height(),
            };
        }
        let frames = (*context).data.cast::<AVHWFramesContext>();
        PixelSize {
            width: (*frames).width.max(1) as u32,
            height: (*frames).height.max(1) as u32,
        }
    }
}
