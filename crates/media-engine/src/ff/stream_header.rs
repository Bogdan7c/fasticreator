//! Заголовок кодека внутри потока: наборы параметров, без которых кадры не прочитать.
//!
//! Описание дорожки составляет FFmpeg, а поток пишет драйвер, и параметры у них расходятся:
//! radeonsi записывает свои. Верны те, что лежат в самом потоке.
//!
//! Расходится и размер кадра: кодер AV1 у AMD работает блоками и вместо 1080 строк пишет 1082.
//! Лишний край чёрный, поэтому файл велит проигрывателю его обрезать.
use ffmpeg_next::{
    Error, Packet, ffi,
    format::{self, stream::StreamMut},
    packet::Ref,
};

/// Описывает дорожку по её первому пакету: заголовок, настоящий размер и обрезка до заказанного.
pub(crate) fn describe_by_first_packet(
    stream: &mut StreamMut<'_>,
    packet: &Packet,
) -> Result<(), Error> {
    // SAFETY: дорожка живёт дольше вызова, и её описание в это время никто не меняет.
    let codec = unsafe { (*(*stream.as_mut_ptr()).codecpar).codec_id };
    if !keeps_header_in_stream(codec)? {
        return Ok(());
    }
    adopt_stream_header(stream, packet)?;
    crop_extra_edge(stream, packet)
}

/// Есть ли у кодека заголовок, который описывает весь поток. У ProRes и APV его нет: каждый кадр
/// описывает себя сам.
fn keeps_header_in_stream(codec: ffi::AVCodecID) -> Result<bool, Error> {
    // SAFETY: описание фильтра — статическая таблица FFmpeg, список кодеков кончается NONE.
    unsafe {
        let filter = header_filter()?;
        let mut supported = (*filter).codec_ids;
        while !supported.is_null() && *supported != ffi::AVCodecID::AV_CODEC_ID_NONE {
            if *supported == codec {
                return Ok(true);
            }
            supported = supported.add(1);
        }
        Ok(false)
    }
}

/// Описание фильтра FFmpeg, который находит заголовок в пакете.
fn header_filter() -> Result<*const ffi::AVBitStreamFilter, Error> {
    // SAFETY: имя — строка с нулём на конце.
    let filter = unsafe { ffi::av_bsf_get_by_name(c"extract_extradata".as_ptr()) };
    if filter.is_null() {
        return Err(Error::BsfNotFound);
    }
    Ok(filter)
}

/// Размер в описании — заказанный. Если кадр больше, описание получает настоящий размер
/// и лишек справа и снизу, который не нужно показывать.
fn crop_extra_edge(stream: &mut StreamMut<'_>, packet: &Packet) -> Result<(), Error> {
    // SAFETY: дорожка живёт дольше вызова, и её описание в это время никто не меняет.
    let parameters = unsafe { &mut *(*stream.as_mut_ptr()).codecpar };
    let Some((width, height)) = encoded_size(parameters.codec_id, packet)? else {
        return Ok(());
    };
    let extra = |encoded: i32, ordered: i32| {
        // Меньше заказанного — потерянный край картинки, это уже брак.
        u32::try_from(encoded - ordered).map_err(|_| Error::InvalidData)
    };
    let right = extra(width, parameters.width)?;
    let bottom = extra(height, parameters.height)?;
    if right == 0 && bottom == 0 {
        return Ok(());
    }
    let (top, left) = (0u32, 0u32);
    // Порядок и запись чисел заданы форматом AV_PKT_DATA_FRAME_CROPPING.
    let cropping = [top, bottom, left, right].map(u32::to_le_bytes);
    let cropping = cropping.as_flattened();
    // SAFETY: список принадлежит описанию, FFmpeg сам расширяет его и потом освобождает.
    unsafe {
        let entry = ffi::av_packet_side_data_new(
            &mut parameters.coded_side_data,
            &mut parameters.nb_coded_side_data,
            ffi::AVPacketSideDataType::AV_PKT_DATA_FRAME_CROPPING,
            cropping.len(),
            0, // flags
        );
        if entry.is_null() {
            return Err(Error::Other { errno: ffi::ENOMEM });
        }
        std::ptr::copy_nonoverlapping(cropping.as_ptr(), (*entry).data, cropping.len());
    }
    (parameters.width, parameters.height) = (width, height);
    Ok(())
}

/// Сколько точек справа и снизу файл просит не показывать.
///
/// Обрезку слева и сверху не читаем: наш экспорт её не пишет, а картинку пришлось бы сдвигать.
pub(crate) fn hidden_edge(stream: &format::stream::Stream<'_>) -> (u32, u32) {
    // SAFETY: описание живёт вместе с дорожкой; размер записи проверен до чтения.
    let numbers = unsafe {
        let parameters = &*(*stream.as_ptr()).codecpar;
        let entry = ffi::av_packet_side_data_get(
            parameters.coded_side_data,
            parameters.nb_coded_side_data,
            ffi::AVPacketSideDataType::AV_PKT_DATA_FRAME_CROPPING,
        );
        if entry.is_null() || (*entry).data.is_null() {
            return (0, 0);
        }
        std::slice::from_raw_parts((*entry).data, (*entry).size)
    };
    match numbers.as_chunks::<4>().0 {
        [_top, bottom, _left, right] => (u32::from_le_bytes(*right), u32::from_le_bytes(*bottom)),
        _ => (0, 0),
    }
}

/// Размер картинки, записанный в самом пакете. `None` — пакет его не называет.
fn encoded_size(codec: ffi::AVCodecID, packet: &Packet) -> Result<Option<(i32, i32)>, Error> {
    let Some(bytes) = packet.data() else {
        return Ok(None);
    };
    let length = i32::try_from(bytes.len()).map_err(|_| Error::InvalidData)?;
    // SAFETY: оба контекста создаются и освобождаются здесь; пакеты FFmpeg дополнены нулями,
    // которые нужны разборщику за концом данных.
    unsafe {
        let parser = ffi::av_parser_init(codec);
        let mut context = ffi::avcodec_alloc_context3(std::ptr::null());
        if parser.is_null() || context.is_null() {
            ffi::av_parser_close(parser);
            ffi::avcodec_free_context(&mut context);
            return Err(Error::DecoderNotFound);
        }
        (*context).codec_id = codec;
        (*parser).flags |= ffi::PARSER_FLAG_COMPLETE_FRAMES;
        let (mut frame, mut frame_length) = (std::ptr::null_mut(), 0);
        ffi::av_parser_parse2(
            parser,
            context,
            &mut frame,
            &mut frame_length,
            bytes.as_ptr(),
            length,
            ffi::AV_NOPTS_VALUE,
            ffi::AV_NOPTS_VALUE,
            -1, // положение в файле неизвестно
        );
        let size = ((*parser).width, (*parser).height);
        ffi::av_parser_close(parser);
        ffi::avcodec_free_context(&mut context);
        Ok((size.0 > 0 && size.1 > 0).then_some(size))
    }
}

/// Кладёт в описание дорожки заголовок из пакета. Если в пакете заголовка нет, описание
/// остаётся прежним: другого источника параметров у файла не будет.
fn adopt_stream_header(stream: &mut StreamMut<'_>, packet: &Packet) -> Result<(), Error> {
    // SAFETY: дорожка живёт дольше вызова, и её описание в это время никто не меняет.
    let parameters = unsafe { (*stream.as_mut_ptr()).codecpar };
    let mut filter = HeaderFilter::new(parameters)?;
    let Some(header) = filter.extract(packet)? else {
        return Ok(());
    };
    let size = header.len();
    let padding = ffi::AV_INPUT_BUFFER_PADDING_SIZE as usize;
    // SAFETY: описание владеет своим заголовком и освобождает его функцией av_free, поэтому
    // новый выделен в FFmpeg. Обнулённый хвост нужен читателям, которые заходят за конец.
    unsafe {
        let copy = ffi::av_mallocz(size + padding).cast::<u8>();
        if copy.is_null() {
            return Err(Error::Other { errno: ffi::ENOMEM });
        }
        std::ptr::copy_nonoverlapping(header.as_ptr(), copy, size);
        ffi::av_freep((&raw mut (*parameters).extradata).cast());
        (*parameters).extradata = copy;
        (*parameters).extradata_size = size as i32;
    }
    Ok(())
}

/// Фильтр FFmpeg, который находит заголовок в пакете любого кодека.
struct HeaderFilter(*mut ffi::AVBSFContext);

impl HeaderFilter {
    fn new(parameters: *const ffi::AVCodecParameters) -> Result<Self, Error> {
        let filter = header_filter()?;
        // SAFETY: описание фильтра вечно; сам фильтр освобождает Drop при любом исходе.
        unsafe {
            let mut context = std::ptr::null_mut();
            check(ffi::av_bsf_alloc(filter, &mut context))?;
            let owned = Self(context);
            check(ffi::avcodec_parameters_copy((*context).par_in, parameters))?;
            check(ffi::av_bsf_init(context))?;
            Ok(owned)
        }
    }

    fn extract(&mut self, packet: &Packet) -> Result<Option<Vec<u8>>, Error> {
        // Фильтр забирает пакет себе, поэтому получает вторую ссылку на те же данные.
        let mut filtered = packet.clone();
        // SAFETY: контекст готов к работе, а данные заголовка живут вместе с `filtered`.
        unsafe {
            use ffmpeg_next::packet::Mut;
            check(ffi::av_bsf_send_packet(self.0, filtered.as_mut_ptr()))?;
            check(ffi::av_bsf_receive_packet(self.0, filtered.as_mut_ptr()))?;
            let mut size = 0;
            let header = ffi::av_packet_get_side_data(
                filtered.as_ptr(),
                ffi::AVPacketSideDataType::AV_PKT_DATA_NEW_EXTRADATA,
                &mut size,
            );
            Ok((!header.is_null()).then(|| std::slice::from_raw_parts(header, size).to_vec()))
        }
    }
}

impl Drop for HeaderFilter {
    fn drop(&mut self) {
        // SAFETY: контекст получен от av_bsf_alloc и больше нигде не хранится.
        unsafe { ffi::av_bsf_free(&mut self.0) }
    }
}

fn check(code: i32) -> Result<(), Error> {
    if code < 0 {
        return Err(Error::from(code));
    }
    Ok(())
}
