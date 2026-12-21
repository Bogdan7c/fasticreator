//! Заголовок кодека внутри потока: наборы параметров, без которых кадры не прочитать.
//!
//! Описание дорожки составляет FFmpeg, а поток пишет драйвер, и параметры у них расходятся:
//! radeonsi записывает свои. Верны те, что лежат в самом потоке.

use ffmpeg_next::{Error, Packet, ffi, format::stream::StreamMut, packet::Ref};

/// Кладёт в описание дорожки заголовок из пакета. Если в пакете заголовка нет, описание
/// остаётся прежним: другого источника параметров у файла не будет.
pub(crate) fn adopt_stream_header(
    stream: &mut StreamMut<'_>,
    packet: &Packet,
) -> Result<(), Error> {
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
        // SAFETY: имя — строка с нулём на конце; фильтр освобождает Drop при любом исходе.
        unsafe {
            let filter = ffi::av_bsf_get_by_name(c"extract_extradata".as_ptr());
            if filter.is_null() {
                return Err(Error::BsfNotFound);
            }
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
