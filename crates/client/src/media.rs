//! Кадр картинкой, участок звука и вывод видео в файл — каждое одним вызовом.
use crate::{Client, Error, Leased, lease::RGBA8};
use protocol::{Delivery, JobId, Lease, Place, ResourceShape, Value};
use std::ops::Deref;

/// Имена, под которыми редактор это отдаёт. Их же называет список возможностей.
const FRAME: &str = "project.frame";
const SOUND: &str = "project.sound";
const EXPORT: &str = "export.video";

/// Кадр проекта в памяти программы.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Пиксели строками сверху вниз, без пропусков: красный, зелёный, синий, непрозрачность, по байту на каждое.
    pub pixels: Vec<u8>,
    /// Версия документа, цвет, отпечаток входов и чего не хватило. Сама аренда уже возвращена.
    pub lease: Lease,
}

/// Участок звука проекта.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    /// Номер первого отсчёта от начала проекта.
    pub first_frame: i64,
    pub rate: u32,
    pub channels: u16,
    /// Отсчёты каналов вперемежку.
    pub samples: Vec<f32>,
    pub lease: Lease,
}

impl Client {
    /// Кадр картинкой. `input` — вход ресурса `project.frame`: `{"at": "1.5s"}`, а ещё размер, качество и вид.
    pub fn picture(&self, input: Value, place: Place) -> Result<Picture, Error> {
        let (lease, pixels) = self.read_whole(FRAME, input, place)?;
        // Другого вида пикселей эта библиотека не поймёт и врать о нём не станет. Что их ровно столько, проверено при чтении.
        let ResourceShape::Picture {
            width,
            height,
            ref pixel,
            ..
        } = lease.shape
        else {
            return Err(Error::Unexpected);
        };
        if pixel != RGBA8 {
            return Err(Error::Unexpected);
        }
        Ok(Picture {
            width,
            height,
            pixels,
            lease,
        })
    }

    /// Участок звука. `input` — вход ресурса `project.sound`: с какого отсчёта и сколько.
    pub fn sound(&self, input: Value, place: Place) -> Result<Sound, Error> {
        let (lease, bytes) = self.read_whole(SOUND, input, place)?;
        let ResourceShape::Sound {
            first_frame,
            rate,
            channels,
            ..
        } = lease.shape
        else {
            return Err(Error::Unexpected);
        };
        let (samples, cut_off) = bytes.as_chunks();
        if !cut_off.is_empty() {
            return Err(Error::Mismatched);
        }
        Ok(Sound {
            first_frame,
            rate,
            channels,
            samples: samples.iter().map(|own| f32::from_le_bytes(*own)).collect(),
            lease,
        })
    }

    /// Ставит вывод видео в очередь. Дождаться его — [`wait_for_job`](Self::wait_for_job), передумать —
    /// [`cancel_job`](Self::cancel_job).
    pub fn export(&self, input: Value) -> Result<JobId, Error> {
        let output = self.act(EXPORT, input)?;
        let job = output["job"].as_u64().ok_or(Error::Unexpected)?;
        Ok(JobId(job))
    }

    /// Берёт ресурс, читает его целиком и сразу возвращает.
    fn read_whole(
        &self,
        resource: &str,
        input: Value,
        place: Place,
    ) -> Result<(Lease, Vec<u8>), Error> {
        let leased: Leased = self.lease(resource, input, place)?;
        // Сжатое или память видеокарты за числа не выдают.
        if leased.delivery != Delivery::Raw {
            return Err(Error::Unexpected);
        }
        let bytes = leased.bytes()?;
        Ok((leased.deref().clone(), bytes))
    }
}
