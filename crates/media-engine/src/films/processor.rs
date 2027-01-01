//! Запись любым видеокодером FFmpeg на процессоре.
//!
//! Обычно кадры через процессор не ходят. Здесь это выбор владельца: формат, которого видеокарта не
//! пишет, иначе не получить. Кадр рисует видеокарта, а процессор забирает его готовым.
use super::{
    FilmMatrix,
    recipe::{CONTAINERS, FilmRate, FilmRecipe},
};
use crate::{
    error::{EngineError, Result},
    export::{
        Container,
        coder::{FrameKind, PictureCoder, mark, nothing_to_repeat},
        encode_error,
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
    Codec, Dictionary, Error, Packet, Rational, codec, color, encoder, ffi, format::Pixel, frame,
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

/// Контейнер для кодека: первый, за который ручается сам FFmpeg и который вправду его пишет. MKV берёт почти любой кодек, но
/// заранее этого не обещает, поэтому остальное достаётся ему, а не вышло ли, покажет запись.
fn container_for(codec: ffi::AVCodecID) -> Container {
    let fits = |container: &Container| {
        if container.refuses(codec) {
            return false;
        }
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

/// Как процессор получает картинку.
enum Hands {
    /// Через поверхность видеоблока: она уже в YUV.
    Card(EncoderSurfaces),
    /// Прямо из видеопамяти: у программной видеокарты проверок видеоблока нет.
    #[cfg(any(test, feature = "test-support"))]
    Plain,
}

pub(super) struct ProcessorTrack {
    encoder: encoder::Video,
    hands: Hands,
    /// Переводчик из формата, в котором картинку отдали. Формат у всех кадров один.
    scaler: Option<(Pixel, scaling::Context)>,
    size: PixelSize,
    format: Pixel,
    matrix: color::Space,
    stream: usize,
    time_base: Rational,
    /// Последний кадр: его могут повторить.
    last: Option<frame::Video>,
}

impl ProcessorTrack {
    /// Как прочесть цвет готового ролика.
    pub(super) fn film_matrix(&self) -> FilmMatrix {
        match self.matrix {
            color::Space::BT470BG => FilmMatrix::Bt601,
            // У RGB матрицы нет, и читатель её не спросит.
            _ => FilmMatrix::Bt709,
        }
    }

    /// Контейнер, в который ляжет этот кодер.
    pub(super) fn container(name: &str) -> Result<Container> {
        let codec = find(name)?;
        // SAFETY: указатель из статической таблицы FFmpeg.
        Ok(container_for(unsafe { (*codec.as_ptr()).id }))
    }

    /// Открывает кодер. Файла под ним ещё нет: его заводит [`join`](PictureCoder::join).
    pub(super) fn start(
        name: &str,
        recipe: &FilmRecipe,
        size: PixelSize,
        source_rate: f64,
        film_rate: FrameRate,
    ) -> Result<Self> {
        let hands = Hands::Card(EncoderSurfaces::new(size, EncoderPicture::Ten)?);
        Self::start_with(hands, name, recipe, size, (source_rate, film_rate))
    }

    /// То же для проверок: видеоблок им недоступен.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn start_plain(
        name: &str,
        recipe: &FilmRecipe,
        size: PixelSize,
        film_rate: FrameRate,
    ) -> Result<Self> {
        let source_rate = f64::from(film_rate.numerator) / f64::from(film_rate.denominator);
        Self::start_with(Hands::Plain, name, recipe, size, (source_rate, film_rate))
    }

    /// `rates` — сколько кадров в секунде у исходника и у ролика.
    fn start_with(
        hands: Hands,
        name: &str,
        recipe: &FilmRecipe,
        size: PixelSize,
        rates: (f64, FrameRate),
    ) -> Result<Self> {
        let (source_rate, film_rate) = rates;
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
        let matrix = matrix_of(codec, format);
        context.set_colorspace(matrix);
        context.set_color_range(range_of(format));
        // MOV хранит матрицу, только если названы все трое. Без неё маленький кадр прочли бы как телевизионный прошлого века, в BT.601.
        context.set_color_primaries(color::Primaries::BT709);
        context.set_color_transfer_characteristic(color::TransferCharacteristic::BT709);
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
        if Self::container(name)?.needs_global_header() {
            context.set_flags(codec::flag::Flags::GLOBAL_HEADER);
        }
        let encoder = context
            .open_as_with(codec, options)
            .map_err(|error| EngineError::Encode(format!("{name}: {error}")))?;
        Ok(Self {
            encoder,
            hands,
            scaler: None,
            size,
            format,
            matrix,
            stream: 0,
            time_base,
            last: None,
        })
    }

    /// Картинка в памяти процессора.
    fn taken(&self, renderer: &mut FrameRenderer, picture: &gpu::Texture) -> Result<frame::Video> {
        match &self.hands {
            Hands::Card(surfaces) => card_picture(surfaces, renderer, picture),
            #[cfg(any(test, feature = "test-support"))]
            Hands::Plain => plain_picture(renderer, picture),
        }
    }

    /// Она же в формате кодера.
    fn translated(&mut self, taken: &frame::Video) -> Result<frame::Video> {
        let from = taken.format();
        let scaler = match &mut self.scaler {
            Some((known, scaler)) if *known == from => scaler,
            other => {
                let fresh = scaler(self.size, from, (self.format, self.matrix))?;
                &mut other.insert((from, fresh)).1
            }
        };
        let mut ready = frame::Video::new(self.format, self.size.width, self.size.height);
        scaler.run(taken, &mut ready).map_err(encode_error)?;
        ready.set_color_space(self.matrix);
        ready.set_color_range(range_of(self.format));
        ready.set_color_primaries(color::Primaries::BT709);
        ready.set_color_transfer_characteristic(color::TransferCharacteristic::BT709);
        Ok(ready)
    }

    fn send(&mut self, mut ready: frame::Video, index: i64, kind: FrameKind) -> Result<()> {
        mark(&mut ready, index, kind);
        self.encoder.send_frame(&ready).map_err(encode_error)?;
        self.last = Some(ready);
        Ok(())
    }
}

impl PictureCoder for ProcessorTrack {
    fn join(&mut self, muxer: &mut Muxer) -> Result<()> {
        let codec = self.encoder.codec().ok_or(Error::EncoderNotFound);
        let mut stream = codec
            .and_then(|codec| muxer.add_stream(codec))
            .map_err(encode_error)?;
        stream.set_parameters(&self.encoder);
        stream.set_time_base(self.time_base);
        stream.set_avg_frame_rate(self.time_base.invert());
        self.stream = stream.index();
        Ok(())
    }

    fn add(
        &mut self,
        renderer: &mut FrameRenderer,
        picture: &gpu::Texture,
        index: i64,
        kind: FrameKind,
    ) -> Result<()> {
        let taken = self.taken(renderer, picture)?;
        let ready = self.translated(&taken)?;
        self.send(ready, index, kind)
    }

    fn repeat(&mut self, index: i64) -> Result<()> {
        let ready = self.last.take().ok_or_else(nothing_to_repeat)?;
        self.send(ready, index, FrameKind::Any)
    }

    fn end(&mut self) -> Result<()> {
        self.encoder.send_eof().map_err(encode_error)
    }

    fn take(&mut self, write: &mut dyn FnMut(Packet) -> Result<()>) -> Result<()> {
        drain(&mut self.encoder, write)
    }

    fn track(&self) -> (usize, Rational) {
        (self.stream, self.time_base)
    }
}

/// Та же картинка через поверхность видеоблока: в YUV её переводит видеокарта.
fn card_picture(
    surfaces: &EncoderSurfaces,
    renderer: &mut FrameRenderer,
    picture: &gpu::Texture,
) -> Result<frame::Video> {
    let surface = surfaces.acquire()?;
    let shared = SharedSurface::import(renderer.gpu(), &surface, gpu::SharedUse::Render)?;
    // Возвращается, когда видеокарта кадр уже дописала.
    renderer.picture_for_encoder(picture, &shared)?;
    let mut taken = frame::Video::empty();
    taken.set_format(SOURCE);
    // SAFETY: приёмник пуст, источник — кадр видеокарты с живым пулом.
    let status = unsafe { ffi::av_hwframe_transfer_data(taken.as_mut_ptr(), surface.as_ptr(), 0) };
    if status < 0 {
        return Err(encode_error(Error::from(status)));
    }
    // P010: по два байта на яркость точки и ещё половина на цвет. Прокси процессорным кодеком — разрешённый владельцем обход видеопамяти.
    let bytes = u64::from(taken.width()) * u64::from(taken.height()) * 3;
    renderer.gpu().note_transfer(
        gpu::TransferDirection::FromCard,
        gpu::TransferReason::Codec,
        bytes,
    );
    Ok(taken)
}

/// Картинка, прочитанная из видеопамяти как есть.
#[cfg(any(test, feature = "test-support"))]
fn plain_picture(renderer: &FrameRenderer, picture: &gpu::Texture) -> Result<frame::Video> {
    let rows = renderer.gpu().read_texture(picture)?;
    let format = match picture.format() {
        gpu::Format::Rgba16Float => Pixel::RGBAF16LE,
        _ => Pixel::RGBA,
    };
    let mut taken = frame::Video::new(format, rows.size.width, rows.size.height);
    let stride = taken.stride(0);
    let row = rows.bytes.len() / rows.size.height as usize;
    let lines = taken.data_mut(0).chunks_mut(stride);
    for (line, bytes) in lines.zip(rows.bytes.chunks(row)) {
        line[..row].copy_from_slice(bytes);
    }
    Ok(taken)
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

fn matrix_of(codec: Codec, format: Pixel) -> color::Space {
    if is_rgb(format) {
        color::Space::RGB
    } else if is_always_bt601(codec.id()) {
        color::Space::BT470BG
    } else {
        color::Space::BT709
    }
}

/// Матрица у этих кодеков одна, и читают их по ней, что бы ни стояло в пометке: иначе ролик верно показал бы только наш редактор.
fn is_always_bt601(codec: codec::Id) -> bool {
    use codec::Id;
    matches!(
        codec,
        Id::MJPEG | Id::LJPEG | Id::AMV | Id::VP8 | Id::SPEEDHQ
    )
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

/// Перевод кадра в формат и матрицу кодера. От видеокарты он приходит в BT.709, и сама библиотека об этом не знает.
fn scaler(
    size: PixelSize,
    from: Pixel,
    (format, matrix): (Pixel, color::Space),
) -> Result<scaling::Context> {
    let mut scaler = scaling::Context::get(
        from,
        size.width,
        size.height,
        format,
        size.width,
        size.height,
        scaling::Flags::BILINEAR | scaling::Flags::ACCURATE_RND,
    )
    .map_err(encode_error)?;
    // SAFETY: контекст жив; таблица коэффициентов статическая.
    let status = unsafe {
        let source = ffi::sws_getCoefficients(ffi::SWS_CS_ITU709);
        let target = ffi::sws_getCoefficients(match matrix {
            color::Space::BT470BG => ffi::SWS_CS_ITU601,
            _ => ffi::SWS_CS_ITU709,
        });
        // Из узкого диапазона — в тот, который ждёт формат.
        ffi::sws_setColorspaceDetails(
            scaler.as_mut_ptr(),
            source,
            0, /* srcRange */
            target,
            i32::from(range_of(format) == color::Range::JPEG),
            0,       /* brightness */
            1 << 16, /* contrast */
            1 << 16, /* saturation */
        )
    };
    if status < 0 {
        // Картинка вышла бы, но в чужих цветах. Причины библиотека не называет.
        let reason = format!("цвет из {from:?} в {format:?} ({matrix:?}) не перевести");
        return Err(EngineError::Encode(reason));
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

    /// Столько точек хватает любому кодеру: мельче DNxHR не берёт.
    const SIDE: PixelSize = PixelSize {
        width: 640,
        height: 360,
    };

    /// Доли красного и синего в яркости.
    type Weights = (f64, f64);

    const BT709: Weights = (0.2126, 0.0722);
    const BT601: Weights = (0.299, 0.114);

    /// Коды цвета: Y, Cb и Cr. `depth` — сколько в коде бит.
    fn codes(color: [f64; 3], (red, blue): Weights, range: color::Range, depth: u32) -> [f64; 3] {
        let light = red * color[0] + (1.0 - red - blue) * color[1] + blue * color[2];
        let (offset, span, chroma) = match range {
            color::Range::JPEG => (0.0, 255.0, 255.0),
            _ => (16.0, 219.0, 224.0),
        };
        let away = |channel: f64, weight: f64| (channel - light) / (2.0 * (1.0 - weight));
        [
            offset + light * span,
            128.0 + away(color[2], blue) * chroma,
            128.0 + away(color[0], red) * chroma,
        ]
        .map(|code| code * f64::from(1_u32 << (depth - 8)))
    }

    /// Ровный цвет таким, каким его отдаёт видеокарта: P010, BT.709, обычный диапазон видео.
    fn from_the_card(color: [f64; 3]) -> frame::Video {
        let [light, blue, red] = codes(color, BT709, color::Range::MPEG, 10)
            .map(|code| ((code.round() as u16) << 6).to_le_bytes());
        let mut taken = frame::Video::new(SOURCE, SIDE.width, SIDE.height);
        for point in taken.data_mut(0).as_chunks_mut::<2>().0 {
            *point = light;
        }
        for pair in taken.data_mut(1).as_chunks_mut::<4>().0 {
            *pair = [blue[0], blue[1], red[0], red[1]];
        }
        taken
    }

    /// Коды посреди кадра по описанию формата и сколько в них бит.
    fn read(ready: &frame::Video) -> ([f64; 3], u32) {
        // SAFETY: описания форматов статические.
        let about = unsafe { &*ffi::av_pix_fmt_desc_get(ready.format().into()) };
        let found = [0, 1, 2].map(|index| {
            let own = about.comp[index];
            let plane = own.plane as usize;
            let rows = ready.plane_height(plane) as usize;
            // Середина левой половины: строк и столбцов у цветности меньше, а цвет везде один.
            let at =
                ready.stride(plane) * (rows / 2) + own.step as usize * 40 + own.offset as usize;
            let bytes = &ready.data(plane)[at..];
            let code = if own.depth > 8 {
                u16::from_le_bytes([bytes[0], bytes[1]])
            } else {
                bytes[0].into()
            };
            f64::from(code >> own.shift)
        });
        (found, about.comp[0].depth as u32)
    }

    /// Каждому кодеру картинка достаётся в его формате, матрице и диапазоне: сверяются сами коды, без сжатия и без нашего читателя.
    #[test]
    fn every_coder_is_given_the_codes_it_will_be_read_by() {
        let coders = [
            ("dnxhd", "profile=dnxhr_hq:pix_fmt=yuv422p"),
            ("mjpeg", ""),
            ("mjpeg", "pix_fmt=yuvj422p"),
            ("mjpeg", "pix_fmt=yuvj444p"),
            ("libx264", ""),
            ("cfhd", ""),
            ("ffv1", ""),
            ("utvideo", "pix_fmt=gbrp"),
        ];
        // Чистые цвета и такие, какими они лежат в лёгкой копии: с запасом по краям.
        let colors = [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0],
            [0.91, 0.08, 0.08],
            [0.5, 0.3, 0.2],
        ];
        for (name, options) in coders {
            let recipe = FilmRecipe {
                coder: crate::films::FilmCoder::Processor(name.to_owned()),
                options: options.to_owned(),
                ..FilmRecipe::default()
            };
            let rate = crate::films::FRAME_RATE;
            let mut track = ProcessorTrack::start_plain(name, &recipe, SIDE, rate).unwrap();
            for color in colors {
                let ready = track.translated(&from_the_card(color)).unwrap();
                let (found, depth) = read(&ready);
                let unit = f64::from(1_u32 << (depth - 8));
                let wanted = if is_rgb(ready.format()) {
                    color.map(|channel| channel * 255.0 * unit)
                } else {
                    let weights = match ready.color_space() {
                        color::Space::BT470BG => BT601,
                        color::Space::BT709 => BT709,
                        other => panic!("{name}: {other:?}"),
                    };
                    codes(color, weights, ready.color_range(), depth)
                };
                let about = format!(
                    "{name} {:?} {color:?}: {found:?} {wanted:?}",
                    ready.format()
                );
                let is_close = found
                    .iter()
                    .zip(wanted)
                    .all(|(one, own)| (one - own).abs() <= 2.0 * unit);
                assert!(is_close, "{about}");
            }
            // JPEG читают только так, что бы ни стояло в пометке.
            if name == "mjpeg" {
                let kept = track.translated(&from_the_card([0.5; 3])).unwrap();
                assert_eq!(kept.color_space(), color::Space::BT470BG);
                assert_eq!(kept.color_range(), color::Range::JPEG);
            }
        }
    }

    /// Библиотека может и отказаться переводить цвет. Ни одному кодеру, который открылся, она не отказывает.
    #[test]
    fn colours_are_translated_for_every_coder() {
        let rate = crate::films::FRAME_RATE;
        let mut translated = 0;
        for coder in processor_coders() {
            let recipe = FilmRecipe {
                coder: crate::films::FilmCoder::Processor(coder.name.clone()),
                options: usual_options(&coder.name).to_owned(),
                ..FilmRecipe::default()
            };
            // Иному кодеру не подходит размер кадра или частота: это не о цвете.
            if let Ok(mut track) = ProcessorTrack::start_plain(&coder.name, &recipe, SIDE, rate) {
                let ready = track.translated(&from_the_card([0.5, 0.3, 0.2]));
                assert!(ready.is_ok(), "{}: {:?}", coder.name, ready.err());
                translated += 1;
            }
        }
        assert!(translated > 0);
    }

    #[test]
    fn a_codec_without_a_promised_container_goes_to_mkv() {
        let container = |name: &str| ProcessorTrack::container(name).unwrap();
        assert_eq!(container("dnxhd"), Container::Mov);
        assert_eq!(container("utvideo"), Container::Mkv);
        // MOV за них ручается, а писать отказывается.
        for (name, wanted) in [
            ("libsvtav1", Container::Mp4),
            ("libvpx-vp9", Container::Mp4),
            ("libvpx", Container::Mkv),
        ] {
            if processor_coders().iter().any(|own| own.name == name) {
                assert_eq!(container(name), wanted, "{name}");
            }
        }
    }
}
