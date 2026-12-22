//! Звук, который можно читать с любого места: обычная скорость, прямой ход, готовый формат.
//!
//! Из такого звука делается и поток вперёд, и обратный ход. Файл читается так через
//! [`AudioReader`], вложенный монтаж — через своё сведение.
use super::audio::{AudioReader, channel_layout};
use crate::{error::Result, time::MediaTime, timeline::AudioFormat};
use ffmpeg_next::{format as sample_format, frame};

pub(crate) trait PlainSound {
    /// В каком виде звук отдаёт отсчёты.
    fn format(&self) -> AudioFormat;
    /// Заполняет `target` отсчётами, начиная с `at`; где звука нет — тишина.
    fn read_at(&mut self, at: i64, target: &mut [f32]) -> Result<()>;
    /// За этим отсчётом звука больше нет.
    fn length(&self) -> i64;
}

/// Файл целиком, без скорости и эффектов.
pub(crate) struct FileSound {
    reader: AudioReader,
    /// Отсчёт, который читатель отдаст следующим.
    next: Option<i64>,
}

impl FileSound {
    pub(crate) const fn new(reader: AudioReader) -> Self {
        Self { reader, next: None }
    }
}

impl PlainSound for FileSound {
    fn format(&self) -> AudioFormat {
        self.reader.shape().format
    }

    fn read_at(&mut self, at: i64, target: &mut [f32]) -> Result<()> {
        let format = self.format();
        if self.next != Some(at) {
            self.reader
                .seek(MediaTime::from_samples(at, format.sample_rate))?;
        }
        self.reader.read(target)?;
        self.next = Some(at + (target.len() / usize::from(format.channels.max(1))) as i64);
        Ok(())
    }

    /// Точной длины звука файл не сообщает; за концом читатель сам отдаёт тишину.
    fn length(&self) -> i64 {
        i64::MAX
    }
}

/// Готовый звук кадрами вперёд: такими их ждёт цепочка скорости.
pub(super) struct PlainStream {
    sound: Box<dyn PlainSound>,
    format: AudioFormat,
    start: i64,
    given: i64,
}

/// Отсчётов в одном кадре: столько же отдаёт большинство кодеков.
const FRAME: i64 = 1024;

impl PlainStream {
    pub(super) fn new(sound: Box<dyn PlainSound>) -> Self {
        Self {
            format: sound.format(),
            sound,
            start: 0,
            given: 0,
        }
    }

    pub(super) const fn rate(&self) -> u32 {
        self.format.sample_rate
    }

    pub(super) fn start_at(&mut self, at: MediaTime) {
        self.start = at.to_samples(self.format.sample_rate);
        self.given = 0;
    }

    pub(super) fn next(&mut self) -> Result<Option<frame::Audio>> {
        let at = self.start + self.given;
        let count = FRAME.min(self.sound.length() - at);
        let Some(length) = usize::try_from(count).ok().filter(|length| *length > 0) else {
            return Ok(None);
        };
        let mut next = packed_frame(self.format, length, self.given);
        self.sound.read_at(at, next.plane_mut(0))?;
        self.given += count;
        Ok(Some(next))
    }
}

/// Пустой кадр f32 вперемежку по каналам; `at` — его место от точки старта.
pub(super) fn packed_frame(format: AudioFormat, length: usize, at: i64) -> frame::Audio {
    let mut packed = frame::Audio::new(
        sample_format::Sample::F32(sample_format::sample::Type::Packed),
        length,
        channel_layout(format.channels),
    );
    packed.set_rate(format.sample_rate);
    packed.set_pts(Some(at));
    packed
}
