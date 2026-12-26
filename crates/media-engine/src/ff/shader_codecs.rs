//! Кодеки, которые FFmpeg считает шейдерами Vulkan: ProRes и APV. Видеоблок их не знает, а
//! процессору пришлось бы гонять кадры через обычную память.
//!
//! У FFmpeg своё устройство Vulkan на той же видеокарте. Кадр переходит к нам тем же путём, что и
//! от видеоблока, — дескриптором DMA-BUF, — поэтому картинки обязаны лежать в памяти так, чтобы
//! её понял чужой: см. [`make_shareable`].
//!
//! Камерные файлы этим путём не читаются: на Radeon 780M кадр ProRes 6K занимает видеокарту на
//! 32 мс, а процессор справляется за 14. Он для готовых кадров, которые мы записали сами.
use super::hardware::{GpuDevice, extra_frames};
use crate::error::{EngineError, Result};
use ffmpeg_next::{Error, ffi::*};
use std::{ffi::c_void, ptr, sync::OnceLock};

/// Число из `vulkan_core.h`: в привязках FFmpeg есть только типы.
const TILING_WITH_MODIFIER: VkImageTiling = 1_000_158_000;

/// `VkImageDrmFormatModifierListCreateInfoEXT`: какие раскладки памяти разрешены.
#[repr(C)]
struct AllowedLayouts {
    kind: i32,
    next: *const c_void,
    count: u32,
    layouts: *const u64,
}

// SAFETY: запись не меняется и указывает на такие же вечные данные.
unsafe impl Sync for AllowedLayouts {}

/// Строка за строкой, без сжатия и плиток (`DRM_FORMAT_MOD_LINEAR`). Эту раскладку понимает любая
/// видеокарта, и служебных частей у неё нет.
static ROW_BY_ROW: u64 = 0;
static LAYOUTS: AllowedLayouts = AllowedLayouts {
    kind: 1_000_158_003,
    next: ptr::null(),
    count: 1,
    layouts: &ROW_BY_ROW,
};

impl GpuDevice {
    /// Общее устройство для шейдерных кодеков.
    pub(crate) fn for_shaders() -> Result<&'static Self> {
        static DEVICE: OnceLock<std::result::Result<GpuDevice, String>> = OnceLock::new();
        DEVICE
            .get_or_init(open)
            .as_ref()
            .map_err(|reason| EngineError::Gpu(reason.as_str().into()))
    }
}

fn open() -> std::result::Result<GpuDevice, String> {
    const VULKAN: AVHWDeviceType = AVHWDeviceType::AV_HWDEVICE_TYPE_VULKAN;
    super::ensure_initialized().map_err(|error| error.to_string())?;
    let mut device = ptr::null_mut();
    // Видеокарт бывает несколько, и нужна та же, что у видеоблока: с ней мы уже делим память.
    if let Ok(video_block) = GpuDevice::shared() {
        // SAFETY: исходное устройство живо до конца процесса, выходной указатель действителен.
        let status =
            unsafe { av_hwdevice_ctx_create_derived(&mut device, VULKAN, video_block.0, 0) };
        if status >= 0 && !device.is_null() {
            return Ok(GpuDevice(device));
        }
    }
    // SAFETY: выходной указатель действителен, остальное необязательно.
    let status = unsafe {
        av_hwdevice_ctx_create(
            &mut device,
            VULKAN,
            ptr::null(),     // device: выбирает FFmpeg
            ptr::null_mut(), // opts
            0,               // flags: у функции нет флагов
        )
    };
    if status < 0 || device.is_null() {
        return Err(Error::from(status).to_string());
    }
    Ok(GpuDevice(device))
}

/// Готовит набор из `count` кадров, больше которых никто разом не держит.
///
/// Запас берётся весь сразу. Набор, который растёт на ходу, FFmpeg 9.1 подвешивает насмерть:
/// создавая кадр под замком набора, он отпускает прежний, а тот возвращается в тот же набор и
/// ждёт того же замка.
///
/// Просит класть картинки так, чтобы их увидело чужое устройство: каждая плоскость отдельно и
/// с раскладкой, у которой есть общепринятое имя. Драйвер AMD сам её не выберет.
///
/// # Safety
/// `context` — ещё не открытый набор кадров устройства Vulkan.
pub(super) unsafe fn make_shareable(context: *mut AVHWFramesContext, count: i32) {
    // SAFETY: набор кадров Vulkan хранит в `hwctx` именно это описание.
    unsafe {
        (*context).format = AVPixelFormat::AV_PIX_FMT_VULKAN;
        (*context).initial_pool_size = count;
        let details = (*context).hwctx.cast::<AVVulkanFramesContext>();
        (*details).tiling = TILING_WITH_MODIFIER;
        // FFmpeg эту запись только читает.
        (*details).create_pnext = (&raw const LAYOUTS).cast_mut().cast();
        (*details).flags = AVVkFrameFlags::AV_VK_FRAME_FLAG_DISABLE_MULTIPLANE;
    }
}

/// Готовит кадры декодера. Не вышло — FFmpeg выберет программный путь, и кадр всё равно придёт.
unsafe extern "C" fn prefer_shaders(
    context: *mut AVCodecContext,
    formats: *const AVPixelFormat,
) -> AVPixelFormat {
    const VULKAN: AVPixelFormat = AVPixelFormat::AV_PIX_FMT_VULKAN;
    let mut cursor = formats;
    // SAFETY: контекст действителен; FFmpeg передаёт список, завершённый AV_PIX_FMT_NONE.
    // Новый набор кадров принадлежит контексту, а при неудаче освобождается здесь же.
    unsafe {
        while *cursor != AVPixelFormat::AV_PIX_FMT_NONE {
            if *cursor == VULKAN {
                let mut frames = ptr::null_mut();
                let device = (*context).hw_device_ctx;
                if avcodec_get_hw_frames_parameters(context, device, VULKAN, &mut frames) >= 0 {
                    make_shareable((*frames).data.cast(), (*context).extra_hw_frames);
                    if av_hwframe_ctx_init(frames) >= 0 {
                        av_buffer_unref(&mut (*context).hw_frames_ctx);
                        (*context).hw_frames_ctx = frames;
                        return VULKAN;
                    }
                    av_buffer_unref(&mut frames);
                }
                break;
            }
            cursor = cursor.add(1);
        }
        // Настоящий формат стоит в списке последним.
        let mut last = formats;
        while *last.add(1) != AVPixelFormat::AV_PIX_FMT_NONE {
            last = last.add(1);
        }
        *last
    }
}

/// Переводит ещё не открытый декодер на шейдеры.
///
/// # Safety
/// `context` указывает на действительный и ещё не открытый контекст декодера.
pub(crate) unsafe fn attach_decoder(
    context: *mut AVCodecContext,
    kept_frames: usize,
) -> Result<()> {
    let extra_frames = extra_frames(kept_frames)?;
    let reference = GpuDevice::for_shaders()?.new_reference()?;
    // SAFETY: контекст действителен по условию; ссылкой дальше владеет libavcodec.
    unsafe {
        (*context).hw_device_ctx = reference;
        (*context).get_format = Some(prefer_shaders);
        // Сам FFmpeg у шейдерных кодеков это число не смотрит, оно для `prefer_shaders`.
        (*context).extra_hw_frames = extra_frames;
    }
    Ok(())
}
