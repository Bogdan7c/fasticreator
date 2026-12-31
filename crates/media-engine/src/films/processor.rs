//! Запись любым видеокодером FFmpeg на процессоре.
//!
//! Обычно кадры через процессор не ходят. Здесь это выбор владельца: формат, которого видеокарта не
//! пишет, иначе не получить. Кадр рисует видеокарта, а процессор забирает его готовым.
use super::recipe::{CONTAINERS, FilmRate, FilmRecipe};
use crate::{
    error::{EngineError, Result},
    export::{
        Container, Step, encode_error,
        muxer::{Muxer, drain},
    },
    ff::hardware::{EncoderPicture, EncoderSurfaces},
    films::FilmQuality,
    render::{FrameRenderer, is_jpeg_format},
    surface::SharedSurface,
    time::FrameRate,
    timeline::PixelSize,
};
use ffmpeg_next::{
    Codec, Dictionary, Error, Rational, codec, color, encoder, ffi, format::Pixel, frame,
    software::scaling,
};
use std::{ffi::CStr, ptr, sync::LazyLock};

/// Кодер, который есть в установленном FFmpeg.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessorCoder {
    pub name: String,
    /// Полное имя словами.
    pub about: String,
}

/// Все видеокодеры FFmpeg, которым хватает процессора и которым подходит обычная картинка.
pub fn processor_coders() -> &'static [ProcessorCoder] {
    // Список у FFmpeg не меняется, пока программа работает.
    static CODERS: LazyLock<Vec<ProcessorCoder>> = LazyLock::new(find_coders);
    &CODERS
}

/// Ключи, с которыми кодер пишет разумную лёгкую копию. Это начало, а не предел: их можно править.
pub fn usual_options(name: &str) -> &'static str {
    match name {
        // Без профиля DNxHR не пишется вовсе.
        "dnxhd" => "profile=dnxhr_lb:pix_fmt=yuv422p",
        "prores_ks" | "prores" | "prores_aw" => "profile=proxy",
        "libx264" | "libx265" => "preset=veryfast:tune=fastdecode",
        "libsvtav1" => "preset=10",
        _ => "",
    }
}

fn find_coders() -> Vec<ProcessorCoder> {
    let mut coders = Vec::new();
    let mut state = ptr::null_mut();
    loop {
        // SAFETY: таблица кодеков FFmpeg статическая, `state` принадлежит этому обходу.
        let raw = unsafe { ffi::av_codec_iterate(&raw mut state) };
        if raw.is_null() {
            break;
        }
        // SAFETY: указатель из статической таблицы.
        let is_suitable = unsafe {
            let of_card = ffi::AV_CODEC_CAP_HARDWARE | ffi::AV_CODEC_CAP_HYBRID;
            ffi::av_codec_is_encoder(raw) != 0
                && (*raw).type_ == ffi::AVMediaType::AVMEDIA_TYPE_VIDEO
                && (*raw).capabilities & of_card as i32 == 0
                && picture_format(raw).is_some()
        };
        if is_suitable {
            // SAFETY: имена в таблице — статические строки; полного может не быть.
            let text = |name: *const std::ffi::c_char| {
                (!name.is_null()).then(|| {
                    unsafe { CStr::from_ptr(name) }
                        .to_string_lossy()
                        .into_owned()
                })
            };
            // SAFETY: указатель из статической таблицы.
            let (name, about) = unsafe { (text((*raw).name), text((*raw).long_name)) };
            if let Some(name) = name {
                coders.push(ProcessorCoder {
                    about: about.unwrap_or_else(|| name.clone()),
                    name,
                });
            }
        }
    }
    coders.sort_by(|one, other| one.name.cmp(&other.name));
    coders
}

/// Контейнер для кодека: первый, за который ручается сам FFmpeg. MKV берёт почти любой кодек, но
/// заранее этого не обещает, поэтому остальное достаётся ему, а не вышло ли, покажет запись.
fn container_for(codec: ffi::AVCodecID) -> Container {
    let fits = |container: &Container| {
        let Ok(name) = std::ffi::CString::new(container.muxer()) else {
            return false;
        };
        // SAFETY: имя кончается нулём; описание контейнера статическое, пустое проверяется.
        unsafe {
            let muxer = ffi::av_guess_format(name.as_ptr(), ptr::null(), ptr::null());
            !muxer.is_null()
                && ffi::avformat_query_codec(muxer, codec, ffi::FF_COMPLIANCE_NORMAL) == 1
        }
    };
    CONTAINERS.into_iter().find(fits).unwrap_or(Container::Mkv)
}

/// Формат кадра, в котором картинка потеряет меньше всего. `None` — кодеру нужна палитра, чёрно-белое
/// или память видеокарты.
fn picture_format(codec: *const ffi::AVCodec) -> Option<Pixel> {
    let mut list = ptr::null();
    let mut count = 0;
    // SAFETY: кодек из статической таблицы; список, который он отдаёт, тоже статический.
    let known = unsafe {
        let status = ffi::avcodec_get_supported_config(
            ptr::null(),
            codec,
            ffi::AVCodecConfig::AV_CODEC_CONFIG_PIX_FORMAT,
            0, /* flags */
            &raw mut list,
            &raw mut count,
        );
        if status < 0 || list.is_null() || count <= 0 {
            return None;
        }
        std::slice::from_raw_parts(list.cast::<ffi::AVPixelFormat>(), count as usize)
    };
    let is_picture = |format: &&ffi::AVPixelFormat| {
        // SAFETY: описания форматов статические.
        unsafe {
            let description = ffi::av_pix_fmt_desc_get(**format);
            let unfit = (ffi::AV_PIX_FMT_FLAG_PAL | ffi::AV_PIX_FMT_FLAG_HWACCEL) as u64;
            !description.is_null()
                && (*description).flags & unfit == 0
                && (*description).nb_components >= 3
        }
    };
    let is_yuv = |format: &&ffi::AVPixelFormat| {
        // SAFETY: описания форматов статические, пустые отсеяны раньше.
        unsafe {
            let description = ffi::av_pix_fmt_desc_get(**format);
            (*description).flags & ffi::AV_PIX_FMT_FLAG_RGB as u64 == 0
        }
    };
    let pictures: Vec<_> = known.iter().filter(is_picture).collect();
    let yuv: Vec<_> = pictures.iter().copied().filter(is_yuv).collect();
    let suitable = if yuv.is_empty() { pictures } else { yuv };
    let best = suitable.into_iter().copied().reduce(|best, next| {
        // SAFETY: обычное сравнение чисел из таблицы; потери нам не нужны.
        unsafe {
            ffi::av_find_best_pix_fmt_of_2(
                best,
                next,
                SOURCE.into(),
                0, /* alpha */
                ptr::null_mut(),
            )
        }
    })?;
    Some(best.into())
}

/// В чём процессор получает кадр от видеокарты.
const SOURCE: Pixel = Pixel::P010LE;

pub(super) struct ProcessorTrack {
    encoder: encoder::Video,
    surfaces: EncoderSurfaces,
    scaler: scaling::Context,
    size: PixelSize,
    format: Pixel,
    stream: usize,
    time_base: Rational,
}

impl ProcessorTrack {
    /// Контейнер, в который ляжет этот кодер.
    pub(super) fn container(name: &str) -> Result<Container> {
        let codec = find(name)?;
        // SAFETY: указатель из статической таблицы FFmpeg.
        Ok(container_for(unsafe { (*codec.as_ptr()).id }))
    }

    pub(super) fn open(
        muxer: &mut Muxer,
        name: &str,
        recipe: &FilmRecipe,
        size: PixelSize,
        source_rate: f64,
        film_rate: FrameRate,
    ) -> Result<Self> {
        let codec = find(name)?;
        let mut wanted = recipe
            .parsed_options()
            .map_err(EngineError::InvalidRequest)?;
        let format = match wanted.remove("pix_fmt") {
            Some(named) => named
                .parse::<Pixel>()
                .map_err(|_| EngineError::InvalidRequest(format!("unknown pix_fmt {named}")))?,
            // SAFETY: указатель из статической таблицы FFmpeg.
            None => picture_format(unsafe { codec.as_ptr() })
                .ok_or_else(|| EngineError::Encode(format!("{name} не берёт обычную картинку")))?,
        };
        let time_base = Rational::new(film_rate.denominator as i32, film_rate.numerator as i32);
        let mut context = codec::context::Context::new_with_codec(codec)
            .encoder()
            .video()
            .map_err(encode_error)?;
        context.set_width(size.width);
        context.set_height(size.height);
        context.set_format(format);
        context.set_time_base(time_base);
        context.set_frame_rate(Some(time_base.invert()));
        context.set_aspect_ratio(Rational::new(1, 1));
        context.set_gop(recipe.keys());
        context.set_max_b_frames(0);
        context.set_colorspace(matrix_of(format));
        context.set_color_range(range_of(format));
        let mut options = Dictionary::new();
        // Часть кодеров FFmpeg держит под замком «только по стандарту»: здесь файл читаем мы сами.
        options.set("strict", "experimental");
        options.set("threads", "auto");
        match recipe.rate {
            FilmRate::Megabits(_) => {
                let stream = recipe.stream(source_rate, film_rate).unwrap_or_default();
                context.set_bit_rate(stream as usize);
            }
            FilmRate::Quality(quality) => set_quality(&mut context, &mut options, codec, quality),
        }
        for (key, value) in &wanted {
            options.set(key, value);
        }
        if muxer.needs_global_header() {
            context.set_flags(codec::flag::Flags::GLOBAL_HEADER);
        }
        let encoder = context
            .open_as_with(codec, options)
            .map_err(|error| EngineError::Encode(format!("{name}: {error}")))?;
        let mut stream = muxer.add_stream(codec).map_err(encode_error)?;
        stream.set_parameters(&encoder);
        stream.set_time_base(time_base);
        stream.set_avg_frame_rate(time_base.invert());
        let stream = stream.index();
        Ok(Self {
            encoder,
            surfaces: EncoderSurfaces::new(size, EncoderPicture::Ten)?,
            scaler: scaler(size, format)?,
            size,
            format,
            stream,
            time_base,
        })
    }

    pub(super) fn add(
        &mut self,
        muxer: &mut Muxer,
        renderer: &mut FrameRenderer,
        picture: &gpu::Texture,
        index: i64,
    ) -> Result<()> {
        let surface = self.surfaces.acquire()?;
        let shared = SharedSurface::import(renderer.gpu(), &surface, gpu::SharedUse::Render)?;
        // Возвращается, когда видеокарта кадр уже дописала.
        renderer.picture_for_encoder(picture, &shared)?;
        let mut taken = frame::Video::empty();
        taken.set_format(SOURCE);
        // SAFETY: приёмник пуст, источник — кадр видеокарты с живым пулом.
        let status =
            unsafe { ffi::av_hwframe_transfer_data(taken.as_mut_ptr(), surface.as_ptr(), 0) };
        if status < 0 {
            return Err(encode_error(Error::from(status)));
        }
        // NV12: полтора байта на точку. Прокси процессорным кодеком — разрешённый владельцем обход видеопамяти.
        let bytes = u64::from(self.size.width) * u64::from(self.size.height) * 3 / 2;
        renderer.gpu().note_transfer(
            gpu::TransferDirection::FromCard,
            gpu::TransferReason::Codec,
            bytes,
        );
        let mut ready = frame::Video::new(self.format, self.size.width, self.size.height);
        self.scaler.run(&taken, &mut ready).map_err(encode_error)?;
        ready.set_pts(Some(index));
        ready.set_color_space(matrix_of(self.format));
        ready.set_color_range(range_of(self.format));
        ready.set_color_primaries(color::Primaries::BT709);
        ready.set_color_transfer_characteristic(color::TransferCharacteristic::BT709);
        self.encoder.send_frame(&ready).map_err(encode_error)?;
        self.drain(muxer, &mut || Ok(()))
    }

    pub(super) fn finish(&mut self, muxer: &mut Muxer, step: Step<'_>) -> Result<()> {
        self.encoder.send_eof().map_err(encode_error)?;
        self.drain(muxer, step)
    }

    fn drain(&mut self, muxer: &mut Muxer, step: Step<'_>) -> Result<()> {
        drain(&mut self.encoder, |packet| {
            muxer.write_picture(packet, self.stream, self.time_base)?;
            step()
        })
    }
}

fn find(name: &str) -> Result<Codec> {
    crate::ff::ensure_initialized()?;
    encoder::find_by_name(name).ok_or_else(|| EngineError::Encode(format!("нет кодера {name}")))
}

fn is_rgb(format: Pixel) -> bool {
    // SAFETY: описания форматов статические.
    unsafe {
        let description = ffi::av_pix_fmt_desc_get(format.into());
        !description.is_null() && (*description).flags & ffi::AV_PIX_FMT_FLAG_RGB as u64 != 0
    }
}

fn matrix_of(format: Pixel) -> color::Space {
    if is_rgb(format) {
        color::Space::RGB
    } else {
        color::Space::BT709
    }
}

/// Какие коды занимает картинка. У JPEG и RGB — все: так их прочтёт любой, что бы ни стояло в
/// пометке.
fn range_of(format: Pixel) -> color::Range {
    if is_rgb(format) || is_jpeg_format(format) {
        color::Range::JPEG
    } else {
        color::Range::MPEG
    }
}

/// Перевод кадра в формат кодера. Матрица одна и та же, BT.709: сама библиотека взяла бы другую.
fn scaler(size: PixelSize, format: Pixel) -> Result<scaling::Context> {
    let mut scaler = scaling::Context::get(
        SOURCE,
        size.width,
        size.height,
        format,
        size.width,
        size.height,
        scaling::Flags::BILINEAR | scaling::Flags::ACCURATE_RND,
    )
    .map_err(encode_error)?;
    // SAFETY: контекст жив; таблица коэффициентов статическая.
    unsafe {
        let matrix = ffi::sws_getCoefficients(ffi::SWS_CS_ITU709);
        // Из узкого диапазона — в тот, который ждёт формат. Для пары форматов без
        // перевода цвета настройка не нужна, и отказ значит только это.
        let _ = ffi::sws_setColorspaceDetails(
            scaler.as_mut_ptr(),
            matrix,
            0, /* srcRange */
            matrix,
            i32::from(range_of(format) == color::Range::JPEG),
            0,       /* brightness */
            1 << 16, /* contrast */
            1 << 16, /* saturation */
        );
    }
    Ok(scaler)
}

/// Ступень точности на языке кодера: у одних она зовётся `crf`, у остальных — шаг квантования.
fn set_quality(
    context: &mut encoder::video::Video,
    options: &mut Dictionary<'_>,
    codec: Codec,
    quality: FilmQuality,
) {
    // SAFETY: класс настроек кодека статический; имя кончается нулём.
    let has_crf = unsafe {
        let class = &raw const (*codec.as_ptr()).priv_class;
        !(*class).is_null()
            && !ffi::av_opt_find(
                class.cast_mut().cast(),
                c"crf".as_ptr(),
                ptr::null(),
                0,
                ffi::AV_OPT_SEARCH_FAKE_OBJ,
            )
            .is_null()
    };
    if has_crf {
        let step = match quality {
            FilmQuality::Compact => "28",
            FilmQuality::Balanced => "21",
            FilmQuality::High => "16",
        };
        options.set("crf", step);
        return;
    }
    let step = match quality {
        FilmQuality::Compact => 8,
        FilmQuality::Balanced => 4,
        FilmQuality::High => 2,
    };
    context.set_flags(codec::flag::Flags::QSCALE);
    context.set_global_quality(step * ffi::FF_QP2LAMBDA);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_holds_what_the_processor_writes_and_nothing_of_the_card() {
        let coders = processor_coders();
        let has = |name: &str| coders.iter().any(|coder| coder.name == name);
        for name in ["dnxhd", "libx264", "utvideo", "prores_ks", "hap"] {
            assert!(has(name), "{name}");
        }
        for name in ["hevc_vaapi", "h264_nvenc", "aac"] {
            assert!(!has(name), "{name}");
        }
        assert!(coders.is_sorted_by(|one, other| one.name < other.name));
    }

    #[test]
    fn a_codec_without_a_promised_container_goes_to_mkv() {
        let container = |name: &str| ProcessorTrack::container(name).unwrap();
        assert_eq!(container("dnxhd"), Container::Mov);
        assert_eq!(container("utvideo"), Container::Mkv);
    }
}
