//! Файл, в который собираются готовые пакеты картинки и звука.
use super::Container;
use crate::{
    error::{EngineError, Result},
    ff::stream_header::describe_by_first_packet,
};
use ffmpeg_next::{Dictionary, Error, Packet, Rational, encoder, ffi, format};
use std::path::{Path, PathBuf};

pub(crate) struct Muxer {
    output: format::context::Output,
    container: Container,
    /// Путь для сообщений: имя, которое выбрал пользователь, а не временное.
    path: PathBuf,
    header: Header,
}

/// Начало файла описывает дорожки, поэтому пишется, когда первый кадр уже показал,
/// какие параметры кодер записал на самом деле.
enum Header {
    /// Пакеты звука, которые обогнали первый кадр.
    WaitsForPicture(Vec<QueuedPacket>),
    Written,
}

struct QueuedPacket {
    packet: Packet,
    stream: usize,
    time_base: Rational,
}

impl Muxer {
    pub(crate) fn create(file: &Path, container: Container, shown_path: &Path) -> Result<Self> {
        let output =
            format::output_as(file, container.muxer()).map_err(|error| EngineError::Output {
                path: shown_path.to_owned(),
                reason: error.to_string(),
            })?;
        Ok(Self {
            output,
            container,
            path: shown_path.to_owned(),
            header: Header::WaitsForPicture(Vec::new()),
        })
    }

    /// Хранит ли контейнер заголовок кодека отдельно от кадров.
    pub(crate) fn needs_global_header(&self) -> bool {
        let flags = self.output.format().flags();
        flags.contains(format::flag::Flags::GLOBAL_HEADER)
    }

    pub(crate) fn add_stream(
        &mut self,
        codec: ffmpeg_next::Codec,
    ) -> std::result::Result<format::stream::StreamMut<'_>, Error> {
        self.output.add_stream(codec)
    }

    /// Пакет картинки. Первый из них открывает файл.
    pub(crate) fn write_picture(
        &mut self,
        packet: Packet,
        stream: usize,
        time_base: Rational,
    ) -> Result<()> {
        if let Header::WaitsForPicture(queued) = &mut self.header {
            let queued = std::mem::take(queued);
            self.write_header(&packet, stream)?;
            self.header = Header::Written;
            for early in queued {
                self.write(early)?;
            }
        }
        self.write(QueuedPacket {
            packet,
            stream,
            time_base,
        })
    }

    pub(crate) fn write_sound(
        &mut self,
        packet: Packet,
        stream: usize,
        time_base: Rational,
    ) -> Result<()> {
        let packet = QueuedPacket {
            packet,
            stream,
            time_base,
        };
        match &mut self.header {
            Header::WaitsForPicture(queued) => {
                queued.push(packet);
                Ok(())
            }
            Header::Written => self.write(packet),
        }
    }

    pub(crate) fn finish(&mut self) -> Result<()> {
        if matches!(self.header, Header::WaitsForPicture(_)) {
            return Err(EngineError::Encode("кодер не отдал ни одного кадра".into()));
        }
        let trailer = self.output.write_trailer();
        trailer.map_err(|error| self.failure(error))
    }

    fn write_header(&mut self, first_picture: &Packet, stream: usize) -> Result<()> {
        if let Some(mut stream) = self.output.stream_mut(stream) {
            describe_by_first_packet(&mut stream, first_picture).map_err(super::encode_error)?;
        }
        let mut options = Dictionary::new();
        if self.container != Container::Mkv {
            // Оглавление в начале файла: ролик из сети начинает играть сразу.
            options.set("movflags", "+faststart");
        }
        // Неизвестные контейнеру параметры FFmpeg возвращает обратно: здесь их не бывает.
        let header = self.output.write_header_with(options).map(|_| ());
        header.map_err(|error| match error {
            // Не диск подвёл: такой дорожки в этом контейнере не бывает.
            Error::InvalidData | Error::Other { errno: ffi::EINVAL } => super::encode_error(error),
            error => self.failure(error),
        })
    }

    fn write(&mut self, queued: QueuedPacket) -> Result<()> {
        let QueuedPacket {
            mut packet,
            stream,
            time_base,
        } = queued;
        // Единицу времени дорожки контейнер выбирает сам, когда пишет начало файла.
        let stream_base = self
            .output
            .stream(stream)
            .map_or(time_base, |stream| stream.time_base());
        packet.set_stream(stream);
        packet.rescale_ts(time_base, stream_base);
        packet
            .write_interleaved(&mut self.output)
            .map_err(|error| self.failure(error))
    }

    fn failure(&self, reason: impl std::fmt::Display) -> EngineError {
        EngineError::Output {
            path: self.path.clone(),
            reason: reason.to_string(),
        }
    }
}

/// Отдаёт `write` всё, что у кодера готово.
pub(crate) fn drain(
    encoder: &mut encoder::Encoder,
    mut write: impl FnMut(Packet) -> Result<()>,
) -> Result<()> {
    loop {
        let mut packet = Packet::empty();
        match encoder.receive_packet(&mut packet) {
            Ok(()) => write(packet)?,
            Err(Error::Eof) => return Ok(()),
            Err(Error::Other { errno }) if errno == ffi::EAGAIN => return Ok(()),
            Err(error) => return Err(super::encode_error(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        decode::{
            stream::Footage,
            video::{Direction, VideoReader},
        },
        test_support::media,
        time::MediaTime,
        timeline::PixelSize,
    };
    use ffmpeg_next::media::Type;
    use std::process::Command;

    /// Поток HEVC без контейнера: заголовок лежит прямо в первом кадре.
    fn stream(name: &str, parameters: &str) -> PathBuf {
        media(
            name,
            &format!(
                "-f lavfi -i testsrc2=s=320x240:r=30:d=0.5 -pix_fmt yuv420p -c:v libx265 \
                 -x265-params log-level=none:{parameters}"
            ),
        )
    }

    const SHOWN: PixelSize = PixelSize {
        width: 320,
        height: 240,
    };

    fn copy_pictures(input: &mut format::context::Input, muxer: &mut Muxer) {
        for (index, (_, mut packet)) in input.packets().enumerate() {
            packet.set_pts(Some(index as i64));
            packet.set_dts(Some(index as i64));
            packet.set_duration(1);
            let time_base = Rational::new(1, 30);
            muxer.write_picture(packet, 0, time_base).unwrap();
        }
        muxer.finish().unwrap();
    }

    fn decoded(file: &Path, filter: &[&str]) -> Vec<u8> {
        let output = Command::new("ffmpeg")
            .args(["-v", "error", "-xerror", "-i"])
            .arg(file)
            .args(filter)
            .args(["-map", "0:v", "-pix_fmt", "yuv420p", "-f", "rawvideo", "-"])
            .output()
            .unwrap();
        let complaints = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{complaints}");
        output.stdout
    }

    /// Так ведёт себя кодер AMD: FFmpeg описал дорожку одними параметрами, а драйвер
    /// закодировал другими. С чужим заголовком вместо картинки получалась серая каша.
    #[test]
    fn file_describes_the_stream_that_was_really_encoded() {
        crate::ff::ensure_initialized().unwrap();
        let real = stream("header-real.hevc", "ctu=16:amp=0:sao=0:qp=20:bframes=0");
        let promised = stream(
            "header-promised.hevc",
            "ctu=64:amp=1:rect=1:qp=35:bframes=0",
        );
        let expected = decoded(&real, &[]);
        for (container, tag) in [
            (Container::Mp4, u32::from_le_bytes(*b"hvc1")),
            (Container::Mov, u32::from_le_bytes(*b"hvc1")),
            (Container::Mkv, 0),
        ] {
            let folder = std::env::temp_dir();
            let file = folder.join(format!("fasticreator-header-{}.bin", std::process::id()));
            let mut muxer = Muxer::create(&file, container, &file).unwrap();
            let promised = format::input(&promised).unwrap();
            let promised = promised.streams().best(Type::Video).unwrap();
            let codec = ffmpeg_next::encoder::find(ffmpeg_next::codec::Id::HEVC).unwrap();
            let mut track = muxer.add_stream(codec).unwrap();
            track.set_parameters(promised.parameters());
            // SAFETY: дорожка жива, поле — простое число.
            unsafe { (*(*track.as_mut_ptr()).codecpar).codec_tag = tag }
            let mut input = format::input(&real).unwrap();
            copy_pictures(&mut input, &mut muxer);
            assert!(
                decoded(&file, &[]) == expected,
                "{container:?}: картинка другая"
            );
            std::fs::remove_file(file).unwrap();
        }
    }

    /// Кодер AV1 у AMD округляет кадр вверх: вместо 1080 строк в потоке 1082.
    #[test]
    fn extra_edge_of_the_encoded_frame_is_never_shown() {
        crate::ff::ensure_initialized().unwrap();
        let wide = media(
            "header-wide.obu",
            "-f lavfi -i testsrc2=s=336x242:r=30:d=0.5 -pix_fmt yuv420p -c:v libsvtav1 -crf 20 -f obu",
        );
        let whole = decoded(&wide, &[]);
        assert_eq!(whole.len() % (336 * 242 * 3 / 2), 0);
        let expected = decoded(&wide, &["-vf", "crop=320:240:0:0"]);
        for container in [Container::Mp4, Container::Mkv] {
            let folder = std::env::temp_dir();
            let file = folder.join(format!("fasticreator-edge-{}.bin", std::process::id()));
            let mut muxer = Muxer::create(&file, container, &file).unwrap();
            let mut input = format::input(&wide).unwrap();
            let codec = ffmpeg_next::encoder::find(ffmpeg_next::codec::Id::AV1).unwrap();
            let mut track = muxer.add_stream(codec).unwrap();
            track.set_parameters(input.stream(0).unwrap().parameters());
            // SAFETY: дорожка жива, поля — простые числа.
            unsafe {
                let parameters = (*track.as_mut_ptr()).codecpar;
                ((*parameters).width, (*parameters).height) = (320, 240);
                (*parameters).codec_tag = 0;
            }
            copy_pictures(&mut input, &mut muxer);
            assert!(decoded(&file, &[]) == expected, "{container:?}");
            // И наш собственный просмотр этот край не показывает.
            let video = crate::analysis::probe(&file).unwrap().video.unwrap();
            assert_eq!(video.display_size, SHOWN, "{container:?}");
            let mut reader =
                VideoReader::open(&file, Footage::Imported, Direction::Forward, 0).unwrap();
            let frame = reader.frame_at(MediaTime::ZERO).unwrap().unwrap().frame;
            assert_eq!((frame.width(), frame.height()), (SHOWN.width, SHOWN.height));
            std::fs::remove_file(file).unwrap();
        }
    }

    #[test]
    fn file_without_a_single_picture_is_an_error() {
        crate::ff::ensure_initialized().unwrap();
        let folder = std::env::temp_dir();
        let file = folder.join(format!("fasticreator-empty-{}.bin", std::process::id()));
        let mut muxer = Muxer::create(&file, Container::Mkv, &file).unwrap();
        assert!(matches!(muxer.finish(), Err(EngineError::Encode(_))));
        std::fs::remove_file(file).unwrap();
    }
}
