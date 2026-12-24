//! Видеокарта для FFmpeg: одно устройство VAAPI на процесс.
//!
//! Кадры рождаются в видеопамяти и остаются там до показа или кодирования.
use crate::error::{EngineError, Result};
use ffmpeg_next::{Error, ffi::*};
use std::{ptr, sync::OnceLock};

/// Сколько кадров очередь показа может удерживать сверх нужд декодера и читателя.
const FRAMES_IN_FLIGHT: usize = 8;

/// Устройство VAAPI со счётчиком ссылок FFmpeg.
pub(crate) struct GpuDevice(*mut AVBufferRef);

// SAFETY: AVBufferRef считает ссылки атомарно, указатель после создания не меняется,
// а AVHWDeviceContext рассчитан на работу из нескольких потоков.
unsafe impl Send for GpuDevice {}
// SAFETY: через общую ссылку создаются только новые ссылки на то же устройство.
unsafe impl Sync for GpuDevice {}

impl GpuDevice {
    /// Общее устройство. Отказ запоминается: видеокарта сама собой не появится.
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
            .map_err(|reason| EngineError::Gpu(reason.clone()))
    }

    /// Новая ссылка на устройство; ею владеет получатель.
    pub(crate) fn new_reference(&self) -> Result<*mut AVBufferRef> {
        // SAFETY: исходная ссылка жива до конца процесса.
        let reference = unsafe { av_buffer_ref(self.0) };
        if reference.is_null() {
            return Err(EngineError::Gpu("не хватило памяти".into()));
        }
        Ok(reference)
    }
}

/// Берёт кадры в видеопамяти. Если профиль видеокарте не по силам, FFmpeg выберет программный.
unsafe extern "C" fn prefer_vaapi(
    context: *mut AVCodecContext,
    formats: *const AVPixelFormat,
) -> AVPixelFormat {
    let mut cursor = formats;
    // SAFETY: контекст действителен; FFmpeg передаёт список, завершённый AV_PIX_FMT_NONE.
    unsafe {
        while is_shareable((*context).sw_pix_fmt) && *cursor != AVPixelFormat::AV_PIX_FMT_NONE {
            if *cursor == AVPixelFormat::AV_PIX_FMT_VAAPI {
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

/// Ищет декодер, который работает на видеокарте. Для AV1 это важно: декодер по умолчанию (dav1d)
/// работает только на процессоре.
pub(crate) fn find_gpu_decoder(codec: AVCodecID) -> Option<*const AVCodec> {
    let mut iterator = ptr::null_mut();
    loop {
        // SAFETY: FFmpeg хранит состояние обхода в `iterator`, кодеки живут вечно.
        let candidate = unsafe { av_codec_iterate(&mut iterator) };
        if candidate.is_null() {
            return None;
        }
        // SAFETY: указатель на кодек только что получен и не равен нулю.
        let matches = unsafe { (*candidate).id == codec && av_codec_is_decoder(candidate) != 0 };
        if matches && supports_vaapi(candidate) {
            return Some(candidate);
        }
    }
}

fn supports_vaapi(codec: *const AVCodec) -> bool {
    for index in 0.. {
        // SAFETY: кодек действителен; конец списка обозначен нулём.
        let config = unsafe { avcodec_get_hw_config(codec, index) };
        if config.is_null() {
            return false;
        }
        // SAFETY: указатель проверен.
        let usable = unsafe {
            (*config).device_type == AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI
                && (*config).methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX as i32 != 0
        };
        if usable {
            return true;
        }
    }
    false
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
    let extra_frames = i32::try_from(FRAMES_IN_FLIGHT + kept_frames)
        .map_err(|_| EngineError::InvalidRequest("слишком большой запас кадров".into()))?;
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
const ENCODER_POOL_SIZE: i32 = 20;

/// Точность отсчётов, которые получит кодер.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EncoderDepth {
    Eight,
    Ten,
}

impl EncoderDepth {
    const fn format(self) -> AVPixelFormat {
        match self {
            Self::Eight => AVPixelFormat::AV_PIX_FMT_NV12,
            Self::Ten => AVPixelFormat::AV_PIX_FMT_P010LE,
        }
    }
}

/// Поверхности в видеопамяти, в которые шейдер рисует кадры для кодера.
pub(crate) struct EncoderSurfaces(*mut AVBufferRef);

// SAFETY: AVBufferRef считает ссылки атомарно, а выдача поверхностей идёт через `&self`
// под собственной блокировкой пула FFmpeg.
unsafe impl Send for EncoderSurfaces {}

impl EncoderSurfaces {
    pub(crate) fn new(
        device: &GpuDevice,
        size: crate::timeline::PixelSize,
        depth: EncoderDepth,
    ) -> Result<Self> {
        // SAFETY: устройство живо; контекст создаётся, заполняется и открывается по порядку,
        // которого требует FFmpeg.
        unsafe {
            let reference = av_hwframe_ctx_alloc(device.0);
            if reference.is_null() {
                return Err(EngineError::Gpu("не хватило памяти".into()));
            }
            let surfaces = Self(reference);
            let context = (*reference).data.cast::<AVHWFramesContext>();
            (*context).format = AVPixelFormat::AV_PIX_FMT_VAAPI;
            (*context).sw_format = depth.format();
            (*context).width = size.width as i32;
            (*context).height = size.height as i32;
            (*context).initial_pool_size = ENCODER_POOL_SIZE;
            let status = av_hwframe_ctx_init(reference);
            if status < 0 {
                return Err(EngineError::Gpu(Error::from(status).to_string()));
            }
            Ok(surfaces)
        }
    }

    /// Новая ссылка на пул; ею владеет получатель.
    pub(crate) fn new_reference(&self) -> Result<*mut AVBufferRef> {
        // SAFETY: исходная ссылка жива вместе со значением.
        let reference = unsafe { av_buffer_ref(self.0) };
        if reference.is_null() {
            return Err(EngineError::Gpu("не хватило памяти".into()));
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
            return Err(EngineError::Gpu(Error::from(status).to_string()));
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
