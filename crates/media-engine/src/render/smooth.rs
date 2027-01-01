//! Плавный кадр: на месте недостающего кадра файла стоит нарисованный.
use super::{FrameRenderer, readers::Reading, retouch::ClipPictures};
use crate::{
    decode::stream::Footage,
    error::Result,
    smooth::{DrawnFrame, Shown, SmoothShelf, Wanted},
    stacks::Lack,
    time::MediaTime,
    timeline::{FrameFill, MediaSegment, VisualClip, VisualContent},
};
use std::path::Path;

/// Читатели нарисованных кадров стоят рядом с читателем клипа: номера клипов до таких чисел не доходят. Куски
/// чередуются, поэтому следующий открывается, пока прежний ещё показан.
const SMOOTH_READERS: [u64; 2] = [u64::MAX - 6, u64::MAX - 7];

/// Какой кадр нужен клипу через `offset` от начала. `None` — клип о плавности не просит.
pub(crate) fn wanted_by<'a>(
    clip: &VisualClip,
    segment: &'a MediaSegment,
    offset: MediaTime,
    frame: MediaTime,
) -> Option<(&'a SmoothShelf, Wanted)> {
    let FrameFill::Smooth(shelf) = &segment.frames else {
        return None;
    };
    let wanted = Wanted::of(segment, offset, frame, shelf.shutter());
    // Выправленные кадры складывают уже после того, как выправили каждый: одним готовым их не заменить.
    let is_possible =
        !segment.pace.is_frozen() && (clip.steady.ready().is_none() || !wanted.is_smeared());
    is_possible.then_some((shelf, wanted))
}

impl FrameRenderer {
    /// Плавный кадр клипа. `None` — его не просили или он ещё не готов.
    pub(super) fn smooth_picture(
        &mut self,
        path: &[u64],
        file: &Path,
        clip: &VisualClip,
        [offset, frame]: [MediaTime; 2],
        backward: bool,
    ) -> Result<Option<ClipPictures>> {
        let VisualContent::Media(segment) = &clip.content else {
            return Ok(None);
        };
        let Some((shelf, wanted)) = wanted_by(clip, segment, offset, frame) else {
            return Ok(None);
        };
        let reading = Reading {
            backward,
            blended: true,
            footage: Footage::Imported,
        };
        let retouch = segment.retouched();
        match shelf.frame(file, retouch.mark(), wanted) {
            None => {
                self.lacking.insert(Lack::SmoothFrame);
                Ok(None)
            }
            Some(Shown::Real(from)) => self.clip_pictures(path, file, &retouch, from, reading),
            Some(Shown::Drawn(drawn)) => {
                let shown = self.drawn_picture(path, &drawn, wanted, reading);
                if let Err(error) = &shown {
                    eprintln!("Плавный кадр не прочитан, соседние смешаны. {error}");
                    shelf.lost(&drawn.film);
                }
                let shown = shown.unwrap_or_default();
                if shown.is_none() {
                    self.lacking.insert(Lack::SmoothFrame);
                }
                Ok(shown)
            }
        }
    }

    fn drawn_picture(
        &mut self,
        path: &[u64],
        drawn: &DrawnFrame,
        wanted: Wanted,
        reading: Reading,
    ) -> Result<Option<ClipPictures>> {
        let key = reader_of(path, drawn);
        let shown = self.source_picture(&key, &drawn.film, drawn.moment, prepared(reading))?;
        if let Some(open) = self.readers.get_mut(&key) {
            open.awaited = false;
        }
        Ok(shown.map(|(picture, decode_path)| ClipPictures {
            pictures: vec![(
                picture.drawn_for((drawn.original, drawn.matrix), wanted.at()),
                1.0,
            )],
            from: wanted.at(),
            until: None,
            decode_path,
        }))
    }

    /// Заранее открывает ролик, из которого клип возьмёт кадр через `offset` от начала.
    pub(super) fn open_smooth_ahead(
        &mut self,
        path: &[u64],
        file: &Path,
        clip: &VisualClip,
        [offset, frame]: [MediaTime; 2],
        reading: Reading,
    ) {
        let VisualContent::Media(segment) = &clip.content else {
            return;
        };
        let shown = wanted_by(clip, segment, offset, frame)
            .and_then(|(shelf, wanted)| shelf.frame(file, segment.retouched().mark(), wanted));
        let Some(Shown::Drawn(drawn)) = shown else {
            return;
        };
        let key = reader_of(path, &drawn);
        let open = self.readers.get(&key);
        if !open.is_some_and(|open| open.reads(&drawn.film)) {
            self.opener.open(
                &key,
                &drawn.film,
                drawn.moment,
                prepared(reading),
                self.trace,
            );
        }
    }
}

const fn prepared(reading: Reading) -> Reading {
    Reading {
        // Кадр ролика уже сложен: соседние ему не нужны.
        blended: false,
        footage: Footage::Prepared,
        ..reading
    }
}

fn reader_of(path: &[u64], drawn: &DrawnFrame) -> Vec<u64> {
    let reader = SMOOTH_READERS[drawn.part as usize % SMOOTH_READERS.len()];
    path.iter().copied().chain([reader]).collect()
}
