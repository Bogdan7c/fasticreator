//! Видеокарта для FFmpeg: по одному устройству на процесс.
//!
//! Обычное — VAAPI, это видеоблок. Второе — Vulkan: шейдерами FFmpeg считает кодеки, которых
//! видеоблок не знает, см. [`super::shader_codecs`].
//!
//! Кадры рождаются в видеопамяти и остаются там до показа или кодирования.
use super::{shader_codecs, video_block::VideoBlock};
use crate::error::{EngineError, Result};
use ffmpeg_next::{Error, ffi::*};
use gpu::GpuFault;
use std::{ptr, sync::OnceLock};

/// Сколько кадров очередь показа может удерживать сверх нужд декодера и читателя.
const FRAMES_IN_FLIGHT: usize = 8;

/// Устройство со счётчиком ссылок FFmpeg.
pub(crate) struct GpuDevice(pub(super) *mut AVBufferRef);

// SAFETY: AVBufferRef считает ссылки атомарно, указатель после создания не меняется,
// а AVHWDeviceContext рассчитан на работу из нескольких потоков.
unsafe impl Send for GpuDevice {}
// SAFETY: через общую ссылку создаются только новые ссылки на то же устройство.
unsafe impl Sync for GpuDevice {}

impl GpuDevice {
    /// Общий видеоблок. Отказ запоминается: видеокарта сама собой не появится.
    pub(crate) fn shared() -> Result<&'static Self> {
        static DEVICE: OnceLock<std::result::Result<GpuDevice, String>> = OnceLock::new();
        DEVICE
            .get_or_init(|| {
                super::ensure_initialized().map_err(|error| error.to_string())?;
                let mut device = ptr::null_mut();
                // SAFETY: выходной указатель действителен, остальное необязательно.
                let status = unsafe {
                    av_hwdevice_ctx_create(
                        &mut device,
                        AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
                        ptr::null(),     // device: выбирает драйвер
                        ptr::null_mut(), // opts
                        0,               // flags: у функции нет флагов
                    )
                };
                if status < 0 || device.is_null() {
                    return Err(Error::from(status).to_string());
                }
                Ok(GpuDevice(device))
            })
            .as_ref()
            .map_err(|reason| EngineError::Gpu(reason.as_str().into()))
    }

    /// Новая ссылка на устройство; ею владеет получатель.
    pub(crate) fn new_reference(&self) -> Result<*mut AVBufferRef> {
        // SAFETY: исходная ссылка жива до конца процесса.
        let reference = unsafe { av_buffer_ref(self.0) };
        if reference.is_null() {
            return Err(no_memory());
        }
        Ok(reference)
    }
}

/// FFmpeg не нашёл места даже для своих описаний кадров.
fn no_memory() -> EngineError {
    EngineError::gpu(GpuFault::OutOfMemory, "не хватило памяти")
}

/// Отказ видеоблока словами FFmpeg.
fn refusal(status: i32) -> EngineError {
    let error = Error::from(status);
    let fault = match error {
        Error::Other { errno: ENOMEM } => GpuFault::OutOfMemory,
        _ => GpuFault::Other,
    };
    EngineError::gpu(fault, error.to_string())
}

/// Берёт кадры в видеопамяти. Если профиль видеокарте не по силам, FFmpeg выберет программный.
///
/// Второй раз об этом спрашивают, когда посреди файла сменился размер или профиль: прежнее место на видеоблоке FFmpeg к этому мигу уже закрыл, и сторож должен о нём узнать.
unsafe extern "C" fn prefer_vaapi(
    context: *mut AVCodecContext,
    formats: *const AVPixelFormat,
) -> AVPixelFormat {
    let mut cursor = formats;
    // SAFETY: контекст действителен; FFmpeg передаёт список, завершённый AV_PIX_FMT_NONE. Поле `opaque` FFmpeg оставляет нам и сам не читает: здесь в нём пометка, что место уже занимали.
    unsafe {
        if !(*context).opaque.is_null() {
            VideoBlock::of_process().decoder_closes();
        }
        while is_shareable((*context).sw_pix_fmt) && *cursor != AVPixelFormat::AV_PIX_FMT_NONE {
            if *cursor == AVPixelFormat::AV_PIX_FMT_VAAPI {
                (*context).opaque = ptr::from_ref(VideoBlock::of_process()).cast_mut().cast();
                return *cursor;
            }
            cursor = cursor.add(1);
        }
        avcodec_default_get_format(context, formats)
    }
}

/// Раскладки, которые шейдер проявки понимает прямо в видеопамяти: 4:2:0, 8 и 10 бит.
pub(crate) fn is_shareable(format: AVPixelFormat) -> bool {
    use AVPixelFormat::*;
    matches!(
        format,
        AV_PIX_FMT_YUV420P
            | AV_PIX_FMT_YUVJ420P
            | AV_PIX_FMT_NV12
            | AV_PIX_FMT_YUV420P10LE
            | AV_PIX_FMT_P010LE
    )
}

/// Ищет декодер, который работает на устройстве вида `device`. Для AV1 это важно: декодер по
/// умолчанию (dav1d) работает только на процессоре.
pub(crate) fn find_gpu_decoder(codec: AVCodecID, device: AVHWDeviceType) -> Option<*const AVCodec> {
    let mut iterator = ptr::null_mut();
    loop {
        // SAFETY: FFmpeg хранит состояние обхода в `iterator`, кодеки живут вечно.
        let candidate = unsafe { av_codec_iterate(&mut iterator) };
        if candidate.is_null() {
            return None;
        }
        // SAFETY: указатель на кодек только что получен и не равен нулю.
        let matches = unsafe { (*candidate).id == codec && av_codec_is_decoder(candidate) != 0 };
        if matches && supports(candidate, device) {
            return Some(candidate);
        }
    }
}

fn supports(codec: *const AVCodec, device: AVHWDeviceType) -> bool {
    for index in 0.. {
        // SAFETY: кодек действителен; конец списка обозначен нулём.
        let config = unsafe { avcodec_get_hw_config(codec, index) };
        if config.is_null() {
            return false;
        }
        // SAFETY: указатель проверен.
        let usable = unsafe {
            (*config).device_type == device
                && (*config).methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX as i32 != 0
        };
        if usable {
            return true;
        }
    }
    false
}

/// Сколько кадров сверх своих нужд должен держать декодер, если владелец оставит себе `kept_frames`.
pub(super) fn extra_frames(kept_frames: usize) -> Result<i32> {
    i32::try_from(FRAMES_IN_FLIGHT + kept_frames)
        .map_err(|_| EngineError::InvalidRequest("слишком большой запас кадров".into()))
}

/// Переводит ещё не открытый декодер на видеокарту.
///
/// # Safety
/// `context` указывает на действительный и ещё не открытый контекст декодера.
pub(crate) unsafe fn attach_decoder(
    context: *mut AVCodecContext,
    device: &GpuDevice,
    kept_frames: usize,
) -> Result<()> {
    let extra_frames = extra_frames(kept_frames)?;
    let reference = device.new_reference()?;
    // SAFETY: контекст действителен по условию; ссылкой дальше владеет libavcodec.
    unsafe {
        (*context).hw_device_ctx = reference;
        (*context).get_format = Some(prefer_vaapi);
        (*context).extra_hw_frames = extra_frames;
    }
    Ok(())
}

/// Запас поверхностей кодера: кадры для B-кадров плюс тот, что рисуется сейчас.
pub(crate) const ENCODER_POOL_SIZE: i32 = 20;

/// Как разложены отсчёты кадра, который получит кодер.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EncoderPicture {
    /// 4:2:0, 8 бит.
    Eight,
    /// 4:2:0, 10 бит.
    Ten,
    /// 4:2:2, 10 бит: цвета по высоте столько же, сколько яркости. Только для кодеков, которые
    /// считают шейдеры.
    Wide,
}

impl EncoderPicture {
    pub(super) const fn format(self) -> AVPixelFormat {
        match self {
            Self::Eight => AVPixelFormat::AV_PIX_FMT_NV12,
            Self::Ten => AVPixelFormat::AV_PIX_FMT_P010LE,
            Self::Wide => AVPixelFormat::AV_PIX_FMT_YUV422P10LE,
        }
    }

    fn device(self) -> Result<&'static GpuDevice> {
        match self {
            Self::Eight | Self::Ten => GpuDevice::shared(),
            Self::Wide => GpuDevice::for_shaders(),
        }
    }
}

/// Поверхности в видеопамяти, в которые шейдер рисует кадры для кодера.
pub(crate) struct EncoderSurfaces(*mut AVBufferRef);

// SAFETY: AVBufferRef считает ссылки атомарно, а выдача поверхностей идёт через `&self`
// под собственной блокировкой пула FFmpeg.
unsafe impl Send for EncoderSurfaces {}

impl EncoderSurfaces {
    pub(crate) fn new(size: crate::timeline::PixelSize, picture: EncoderPicture) -> Result<Self> {
        let device = picture.device()?;
        // SAFETY: устройство живо; контекст создаётся, заполняется и открывается по порядку,
        // которого требует FFmpeg.
        unsafe {
            let reference = av_hwframe_ctx_alloc(device.0);
            if reference.is_null() {
                return Err(no_memory());
            }
            let surfaces = Self(reference);
            let context = (*reference).data.cast::<AVHWFramesContext>();
            (*context).format = AVPixelFormat::AV_PIX_FMT_VAAPI;
            (*context).sw_format = picture.format();
            (*context).width = size.width as i32;
            (*context).height = size.height as i32;
            (*context).initial_pool_size = ENCODER_POOL_SIZE;
            if picture == EncoderPicture::Wide {
                shader_codecs::make_shareable(context, ENCODER_POOL_SIZE);
            }
            let status = av_hwframe_ctx_init(reference);
            if status < 0 {
                return Err(refusal(status));
            }
            Ok(surfaces)
        }
    }

    /// Новая ссылка на пул; ею владеет получатель.
    pub(crate) fn new_reference(&self) -> Result<*mut AVBufferRef> {
        // SAFETY: исходная ссылка жива вместе со значением.
        let reference = unsafe { av_buffer_ref(self.0) };
        if reference.is_null() {
            return Err(no_memory());
        }
        Ok(reference)
    }

    /// Свободная поверхность. Занятая возвращается в пул, когда её отпустит кодер.
    pub(crate) fn acquire(&self) -> Result<ffmpeg_next::frame::Video> {
        let mut surface = ffmpeg_next::frame::Video::empty();
        // SAFETY: пул открыт, кадр пуст.
        let status = unsafe {
            av_hwframe_get_buffer(self.0, surface.as_mut_ptr(), 0 /* flags */)
        };
        if status < 0 {
            return Err(refusal(status));
        }
        Ok(surface)
    }
}

impl Drop for EncoderSurfaces {
    fn drop(&mut self) {
        // SAFETY: собственная ссылка освобождается ровно один раз.
        unsafe { av_buffer_unref(&mut self.0) }
    }
}
