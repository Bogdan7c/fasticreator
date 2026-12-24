//! Кадр клипа, у которого убран шум: чистый материал лежит рядом с файлом, как лёгкая копия.
use super::{
    FrameRenderer, SourcePicture,
    exposure::{Exposed, in_turn},
    proxy::FootageFrame,
    readers::Reading,
};
use crate::{
    copies::CopyFrame,
    decode::stream::{DecodePath, Footage},
    denoise::NoiseCleaning,
    error::Result,
    time::MediaTime,
    timeline::PixelSize,
};
use gpu::Texture;
use std::path::Path;

/// Читатели чистого материала стоят рядом с читателем клипа: номера клипов до таких чисел не доходят. Куски чередуются,
/// поэтому следующий открывается, пока прежний ещё показан.
const CLEAN_READERS: [u64; 2] = [u64::MAX - 8, u64::MAX - 9];
/// Имя читателя для файла, у которого клипа нет.
const NO_CLIP: [u64; 1] = [0];

/// Из чего складывается один кадр файла.
pub(super) struct ClipPictures {
    pub(super) pictures: Exposed,
    pub(super) from: MediaTime,
    pub(super) until: Option<MediaTime>,
    pub(super) decode_path: DecodePath,
}

impl FrameRenderer {
    /// Кадр файла в его момент `at`, каким его хочет клип. Пока чистый не готов, виден оригинал.
    pub(super) fn clip_pictures(
        &mut self,
        clip: &[u64],
        file: &Path,
        noise: Option<&NoiseCleaning>,
        at: MediaTime,
        reading: Reading,
    ) -> Result<Option<ClipPictures>> {
        let clean = noise.and_then(|noise| {
            let copy = noise.shelf.frame(file, at.max(MediaTime::ZERO))?;
            let picture = self.clean_picture(clip, noise, &copy, reading)?;
            Some((copy, picture, f32::from(noise.percent.min(100)) / 100.0))
        });
        // Без остатка чистая картинка оригинал и не читает.
        if let Some((copy, (picture, decode_path), 1.0)) = clean {
            return Ok(Some(ClipPictures {
                pictures: vec![(picture, 1.0)],
                from: copy.from,
                until: copy.until,
                decode_path,
            }));
        }
        let Some(own) = self.file_picture(clip, file, at, reading)? else {
            return Ok(None);
        };
        let pictures = match clean {
            Some((_, (picture, _), share)) => {
                in_turn(vec![(picture, share), (own.picture, 1.0 - share)])
            }
            None => vec![(own.picture, 1.0)],
        };
        Ok(Some(ClipPictures {
            pictures,
            from: own.from,
            until: own.until,
            decode_path: own.decode_path,
        }))
    }

    /// `None` — ролик не прочитался: кадр возьмут из оригинала, а кусок сделают заново.
    fn clean_picture(
        &mut self,
        clip: &[u64],
        noise: &NoiseCleaning,
        copy: &CopyFrame,
        reading: Reading,
    ) -> Option<(SourcePicture, DecodePath)> {
        let shown = self.clean_source(clip, copy, reading);
        let reason = match shown {
            Ok(Some((picture, path))) => {
                return Some((picture.standing_for(copy.original, copy.from), path));
            }
            Ok(None) => "в ролике нет кадров".to_owned(),
            Err(error) => error.to_string(),
        };
        eprintln!("Чистый материал не прочитан, кадр взят из оригинала. {reason}");
        noise.shelf.lost(&copy.film);
        None
    }

    fn clean_source(
        &mut self,
        clip: &[u64],
        copy: &CopyFrame,
        reading: Reading,
    ) -> Result<Option<(SourcePicture, DecodePath)>> {
        let key = reader_of(clip, copy);
        let shown = self.source_picture(&key, &copy.film, copy.moment, prepared(reading))?;
        if let Some(open) = self.readers.get_mut(&key) {
            open.awaited = false;
        }
        Ok(shown)
    }

    /// Заранее открывает чистый ролик, из которого клип возьмёт кадр `at`. Отвечает, есть ли он.
    pub(super) fn open_clean_ahead(
        &mut self,
        clip: &[u64],
        file: &Path,
        noise: Option<&NoiseCleaning>,
        at: MediaTime,
        reading: Reading,
    ) -> bool {
        let Some(copy) = noise.and_then(|noise| noise.shelf.frame(file, at.max(MediaTime::ZERO)))
        else {
            return false;
        };
        let key = reader_of(clip, &copy);
        if !self
            .readers
            .get(&key)
            .is_some_and(|open| open.reads(&copy.film))
        {
            self.opener
                .open(&key, &copy.film, copy.moment, prepared(reading));
        }
        noise.is_some_and(|noise| noise.percent >= 100)
    }

    /// Числа кадра `frame`, уложенные для копии размера `size`, но уже без шума. Нет чистого — отдаёт как есть.
    pub(crate) fn packed_clean(
        &mut self,
        file: &Path,
        frame: &FootageFrame,
        noise: Option<&NoiseCleaning>,
        size: PixelSize,
    ) -> Result<Texture> {
        const READING: Reading = Reading {
            backward: false,
            blended: false,
            footage: Footage::Prepared,
        };
        let Some((noise, copy)) =
            noise.and_then(|noise| Some((noise, noise.shelf.frame(file, frame.from)?)))
        else {
            return self.packed_picture(frame, size);
        };
        let share = f32::from(noise.percent.min(100)) / 100.0;
        match self.clean_source(&NO_CLIP, &copy, READING)? {
            Some((picture, _)) => self.packed_mix(frame, picture.already_packed(), share, size),
            None => self.packed_picture(frame, size),
        }
    }
}

const fn prepared(reading: Reading) -> Reading {
    Reading {
        footage: Footage::Prepared,
        ..reading
    }
}

fn reader_of(clip: &[u64], copy: &CopyFrame) -> Vec<u64> {
    let reader = CLEAN_READERS[copy.part as usize % CLEAN_READERS.len()];
    clip.iter().copied().chain([reader]).collect()
}
