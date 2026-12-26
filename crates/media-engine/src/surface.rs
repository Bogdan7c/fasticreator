//! Поверхности FFmpeg в общей видеопамяти. Пиксели не копируются: декодер, кодер и шейдеры
//! видят одну и ту же память через дескриптор DMA-BUF.
use crate::{
    error::{EngineError, Result},
    timeline::PixelSize,
};
use ffmpeg_next::{Error, ffi::*, format::Pixel, frame};
use gpu::{Format, Gpu, GpuFault, SharedPlane, SharedUse, Texture};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::os::fd::BorrowedFd;

/// Дольше исправная видеокарта один кадр не пишет.
const FRAME_PATIENCE: Timespec = Timespec {
    tv_sec: 5,
    tv_nsec: 0,
};

/// Поверхность FFmpeg, видимая как наши текстуры: яркость, затем цвета вместе или порознь.
/// Пока значение живо, FFmpeg не отдаст поверхность под другой кадр.
pub(crate) struct SharedSurface {
    pub(crate) planes: Vec<Texture>,
    /// Полный размер поверхности: декодер округляет его вверх, видимый кадр может быть меньше.
    pub(crate) allocated: PixelSize,
    /// Как разложены отсчёты.
    pub(crate) format: Pixel,
    /// Держит экспорт поверхности и сам исходный кадр.
    _mapping: frame::Video,
}

// SAFETY: после импорта кадр только хранится и освобождается; счётчики FFmpeg атомарны.
unsafe impl Send for SharedSurface {}
// SAFETY: через общую ссылку доступны только текстуры, они сами потокобезопасны.
unsafe impl Sync for SharedSurface {}

fn gpu_error(stage: &str, reason: impl std::fmt::Display) -> EngineError {
    EngineError::Gpu(format!("{stage}: {reason}").into())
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
    /// Открывает кадр видеокарты для шейдеров. Возвращается, когда его уже дописали.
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
        let Allocated {
            size,
            format,
            chroma,
        } = allocated(surface)?;
        let layer_count = description.nb_layers as usize;
        let mut planes = Vec::with_capacity(layer_count);
        for (index, layer) in description.layers[..layer_count].iter().enumerate() {
            let plane_format = plane_format(layer.format).ok_or_else(|| {
                gpu_error(
                    "импорт кадра",
                    format!("неизвестный формат {:#x}", layer.format),
                )
            })?;
            if layer.nb_planes != 1 {
                // Сжатую раскладку без её служебной части не прочитать.
                return Err(gpu_error("импорт кадра", "память кадра сжата"));
            }
            // Первая плоскость — яркость, четвёртая — непрозрачность: обе в полный размер.
            let (across, down) = match index {
                1 | 2 => chroma,
                _ => (1, 1),
            };
            let plane = layer.planes[0];
            let object = description.objects[plane.object_index as usize];
            // SAFETY: дескриптор жив, пока жив экспорт кадра.
            let fd = unsafe { BorrowedFd::borrow_raw(object.fd) };
            wait_until_written(fd)?;
            planes.push(gpu.import_plane(
                &SharedPlane {
                    fd,
                    modifier: object.format_modifier,
                    offset: plane.offset as u64,
                    pitch: plane.pitch as u64,
                    format: plane_format,
                    size: gpu::Size::new(size.width.div_ceil(across), size.height.div_ceil(down)),
                },
                usage,
            )?);
        }
        Ok(Self {
            planes,
            allocated: size,
            format,
            _mapping: mapping,
        })
    }
}

/// Видеоблок FFmpeg дожидается сам, а шейдерный кодек вместо этого оставляет на памяти метку «ещё
/// пишется». Vulkan её не смотрит, поэтому ждём здесь.
fn wait_until_written(memory: BorrowedFd<'_>) -> Result<()> {
    let mut waited = [PollFd::from_borrowed_fd(memory, PollFlags::IN)];
    let ready = rustix::io::retry_on_intr(|| poll(&mut waited, Some(&FRAME_PATIENCE)))
        .map_err(|error| gpu_error("ожидание кадра", error))?;
    if ready == 0 {
        return Err(EngineError::gpu(
            GpuFault::Timeout,
            "ожидание кадра: видеокарта не ответила",
        ));
    }
    Ok(())
}

/// Какой поверхность создал её владелец.
struct Allocated {
    /// Vulkan обязан видеть её в том размере, в котором её создал драйвер видео.
    size: PixelSize,
    format: Pixel,
    /// Во сколько раз цветность мельче яркости по ширине и высоте.
    chroma: (u32, u32),
}

fn allocated(surface: &frame::Video) -> Result<Allocated> {
    // SAFETY: у аппаратного кадра контекст кадров живёт вместе с самим кадром, а описания форматов
    // — статическая таблица FFmpeg.
    unsafe {
        let context = (*surface.as_ptr()).hw_frames_ctx;
        if context.is_null() {
            return Err(gpu_error("импорт кадра", "кадр не из видеопамяти"));
        }
        let frames = &*(*context).data.cast::<AVHWFramesContext>();
        let layout = av_pix_fmt_desc_get(frames.sw_format)
            .as_ref()
            .ok_or_else(|| gpu_error("импорт кадра", "раскладка неизвестна"))?;
        Ok(Allocated {
            size: PixelSize {
                width: frames.width.max(1) as u32,
                height: frames.height.max(1) as u32,
            },
            format: frames.sw_format.into(),
            chroma: (1 << layout.log2_chroma_w, 1 << layout.log2_chroma_h),
        })
    }
}
