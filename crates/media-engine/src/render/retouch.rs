//! Кадр клипа, материал которого отретуширован: убран шум, прибавлены детали. Готовое лежит рядом с файлом
//! покадровыми копиями; чего ещё нет, на том месте виден прежний материал.
use super::{
    FrameRenderer, SourcePicture,
    exposure::{Exposed, in_turn},
    proxy::FootageFrame,
    readers::Reading,
};
use crate::{
    copies::{CopyFrame, CopyLook, CopyShelf},
    decode::stream::{DecodePath, Footage},
    error::Result,
    stacks::Lack,
    time::MediaTime,
    timeline::{PixelSize, Retouch},
};
use gpu::Texture;
use std::path::Path;

/// Читатели копий стоят рядом с читателем клипа: номера клипов до таких чисел не доходят. Куски чередуются, поэтому
/// следующий открывается, пока прежний ещё показан.
const CLEAN_READERS: [u64; 2] = [u64::MAX - 8, u64::MAX - 9];
const DETAIL_READERS: [u64; 2] = [u64::MAX - 10, u64::MAX - 11];
/// Имя читателя для файла, у которого клипа нет.
const NO_CLIP: [u64; 1] = [0];

/// Из чего складывается один кадр файла.
pub(super) struct ClipPictures {
    pub(super) pictures: Exposed,
    pub(super) from: MediaTime,
    pub(super) until: Option<MediaTime>,
    pub(super) decode_path: DecodePath,
}

/// Готовый слой ретуши: кадр копии и сколько от него взять. Что останется, добирает слой под ним.
struct Layer {
    copy: CopyFrame,
    share: f32,
    readers: [u64; 2],
}

impl Layer {
    fn of<L: CopyLook>(
        shelf: &CopyShelf<L>,
        percent: u8,
        readers: [u64; 2],
        file: &Path,
        at: MediaTime,
    ) -> Option<Self> {
        Some(Self {
            copy: shelf.frame(file, at.max(MediaTime::ZERO))?,
            share: f32::from(percent.min(100)) / 100.0,
            readers,
        })
    }

    fn reader(&self, clip: &[u64]) -> Vec<u64> {
        let reader = self.readers[self.copy.part as usize % self.readers.len()];
        clip.iter().copied().chain([reader]).collect()
    }
}

/// Готовые слои от верхнего к нижнему, не ниже первого сплошного.
fn layers(retouch: &Retouch, file: &Path, at: MediaTime) -> Vec<Layer> {
    let detail = retouch
        .detail
        .as_ref()
        .and_then(|detail| Layer::of(&detail.shelf, detail.percent, DETAIL_READERS, file, at));
    let clean = retouch
        .noise
        .as_ref()
        .and_then(|noise| Layer::of(&noise.shelf, noise.percent, CLEAN_READERS, file, at));
    let mut layers: Vec<_> = detail.into_iter().chain(clean).collect();
    if let Some(whole) = layers.iter().position(|layer| layer.share >= 1.0) {
        layers.truncate(whole + 1);
    }
    layers
}

/// Не хватает ли чего-то среди готовых слоёв. Сплошные детали закрывают собой чистку: под ними её не видно.
fn is_incomplete(retouch: &Retouch, layers: &[Layer]) -> bool {
    let has = |readers| layers.iter().any(|layer| layer.readers == readers);
    let is_covered = layers.first().is_some_and(|layer| layer.share >= 1.0);
    let lacks_detail = retouch.detail.is_some() && !has(DETAIL_READERS);
    let lacks_clean = retouch.noise.is_some() && !has(CLEAN_READERS) && !is_covered;
    lacks_detail || lacks_clean
}

impl FrameRenderer {
    /// Кадр файла в его момент `at`, каким его хочет клип.
    pub(super) fn clip_pictures(
        &mut self,
        clip: &[u64],
        file: &Path,
        retouch: &Retouch,
        at: MediaTime,
        reading: Reading,
    ) -> Result<Option<ClipPictures>> {
        let mut shown: Option<ClipPictures> = None;
        // Сколько картинки ещё не набрано.
        let mut rest = 1.0;
        let ready = layers(retouch, file, at);
        if is_incomplete(retouch, &ready) {
            self.lacking.insert(Lack::ImprovedCopy);
        }
        for layer in ready {
            let Some((picture, decode_path)) = self.layer_picture(clip, retouch, &layer, reading)
            else {
                self.lacking.insert(Lack::ImprovedCopy);
                continue;
            };
            let part = (picture, rest * layer.share);
            rest *= 1.0 - layer.share;
            match &mut shown {
                Some(shown) => shown.pictures.push(part),
                None => {
                    shown = Some(ClipPictures {
                        pictures: vec![part],
                        from: layer.copy.from,
                        until: layer.copy.until,
                        decode_path,
                    });
                }
            }
        }
        // Без остатка готовое оригинал и не читает.
        if rest > 0.0 {
            let Some(own) = self.file_picture(clip, file, at, reading)? else {
                return Ok(None);
            };
            let mut pictures = shown.map(|shown| shown.pictures).unwrap_or_default();
            pictures.push((own.picture, rest));
            shown = Some(ClipPictures {
                pictures,
                from: own.from,
                until: own.until,
                decode_path: own.decode_path,
            });
        }
        Ok(shown.map(|shown| ClipPictures {
            pictures: in_turn(shown.pictures),
            ..shown
        }))
    }

    /// `None` — ролик не прочитался: кадр возьмут из того, что под ним, а кусок сделают заново.
    fn layer_picture(
        &mut self,
        clip: &[u64],
        retouch: &Retouch,
        layer: &Layer,
        reading: Reading,
    ) -> Option<(SourcePicture, DecodePath)> {
        let copy = &layer.copy;
        let reason = match self.copy_source(clip, layer, reading) {
            Ok(Some((picture, path))) => {
                return Some((
                    picture.standing_for((copy.original, copy.matrix), copy.from),
                    path,
                ));
            }
            Ok(None) => "в ролике нет кадров".to_owned(),
            Err(error) => error.to_string(),
        };
        eprintln!("Готовый материал не прочитан, кадр взят из оригинала. {reason}");
        // Каждая полка сама знает, её ли это ролик.
        if let Some(noise) = retouch
            .noise
            .as_ref()
            .filter(|_| layer.readers == CLEAN_READERS)
        {
            noise.shelf.lost(&copy.film);
        }
        if let Some(detail) = retouch
            .detail
            .as_ref()
            .filter(|_| layer.readers == DETAIL_READERS)
        {
            detail.shelf.lost(&copy.film);
        }
        None
    }

    fn copy_source(
        &mut self,
        clip: &[u64],
        layer: &Layer,
        reading: Reading,
    ) -> Result<Option<(SourcePicture, DecodePath)>> {
        let key = layer.reader(clip);
        let copy = &layer.copy;
        let shown = self.source_picture(&key, &copy.film, copy.moment, prepared(reading))?;
        if let Some(open) = self.readers.get_mut(&key) {
            open.awaited = false;
        }
        Ok(shown)
    }

    /// Заранее открывает готовые ролики, из которых клип возьмёт кадр `at`. Отвечает, обойдётся ли он без оригинала.
    pub(super) fn open_retouched_ahead(
        &mut self,
        clip: &[u64],
        file: &Path,
        retouch: &Retouch,
        at: MediaTime,
        reading: Reading,
    ) -> bool {
        let layers = layers(retouch, file, at);
        for layer in &layers {
            let key = layer.reader(clip);
            let copy = &layer.copy;
            let open = self.readers.get(&key);
            if !open.is_some_and(|open| open.reads(&copy.film)) {
                self.opener
                    .open(&key, &copy.film, copy.moment, prepared(reading), self.trace);
            }
        }
        layers.last().is_some_and(|layer| layer.share >= 1.0)
    }

    /// Числа кадра `frame`, уложенные для копии размера `size`, после ретуши. Чего нет — берётся как есть.
    pub(crate) fn packed_retouched(
        &mut self,
        file: &Path,
        frame: &FootageFrame,
        retouch: &Retouch,
        size: PixelSize,
    ) -> Result<Texture> {
        const READING: Reading = Reading {
            backward: false,
            blended: false,
            footage: Footage::Prepared,
        };
        // Каждая следующая картинка ложится поверх прошлых, поэтому оригинал первый.
        let mut pictures = vec![(frame.picture.clone().packed(), 1.0)];
        for layer in layers(retouch, file, frame.from).into_iter().rev() {
            if let Some((picture, _)) = self.copy_source(&NO_CLIP, &layer, READING)? {
                if layer.share >= 1.0 {
                    pictures.clear();
                }
                pictures.push((picture.already_packed(layer.copy.matrix), layer.share));
            }
        }
        self.packed_pictures(&pictures, size)
    }
}

const fn prepared(reading: Reading) -> Reading {
    Reading {
        footage: Footage::Prepared,
        ..reading
    }
}
