//! Участки файла: где кончается один и начинается другой.
use super::Spoken;
use crate::{
    decode::audio::{AudioReader, AudioShape},
    error::{EngineError, Result},
    time::{MediaRange, MediaTime},
    timeline::{AudioFormat, PlaybackSpeed},
};
use neural::speech::{self, RATE};
use std::{
    ops::{Range, RangeInclusive},
    path::Path,
};

/// Длина участка в секундах. Большой модели на него нужно секунд двадцать: столько самое
/// большее ждать, пока она займётся местом под курсором.
const SECONDS: i64 = 120;
/// Насколько граница вправе отойти, чтобы попасть в паузу.
const MARGIN_SECONDS: i64 = 10;

/// Столько звука читают, не спрашивая, нужен ли он ещё.
const PORTION_SECONDS: usize = 10;

/// Номер участка от начала файла.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct Section(pub(super) u64);

/// Кусок участка, который модель услышит целиком.
pub(super) struct Piece {
    pub(super) start: MediaTime,
    pub(super) sound: Vec<f32>,
    /// Текст, если он уже есть: тогда в звуке ищут только его слова.
    pub(super) phrases: Option<Vec<Spoken>>,
}

impl Piece {
    /// Отрезок файла, который кусок занимает.
    pub(super) fn range(&self) -> MediaRange {
        let length = MediaTime::from_samples(self.sound.len() as i64, RATE);
        MediaRange::new(self.start, self.start.saturating_add(length))
    }
}

impl Section {
    /// Участок, на который приходится момент, если бы границы не сдвигались.
    pub(super) fn at(at: MediaTime) -> Self {
        let seconds = at.to_samples(RATE) / i64::from(RATE);
        Self(u64::try_from(seconds / SECONDS).unwrap_or(0))
    }

    /// Участки, в которых может лежать речь отрезка. Граница плавает, поэтому у края отрезка
    /// нужен и соседний.
    pub(super) fn around(range: MediaRange) -> RangeInclusive<Self> {
        let margin = MediaTime::from_secs_f64(MARGIN_SECONDS as f64);
        Self::at(range.start.saturating_sub(margin))..=Self::at(range.end.saturating_add(margin))
    }

    /// Участки, которые закрывают отрезок файла, от `focus` к краям.
    pub(super) fn between(range: MediaRange, focus: MediaTime) -> Vec<Self> {
        let around = Self::around(range);
        let nearest = Self::at(focus).0;
        let mut sections: Vec<_> = (around.start().0..=around.end().0).map(Self).collect();
        sections.sort_by_key(|section| (section.0.abs_diff(nearest), section.0));
        sections
    }

    /// Читает участок и режет его на куски. За концом файла кусков нет. `go_on` спрашивают после каждой порции звука: читать дальше или бросить.
    pub(super) fn read(self, source: &Path, go_on: &mut dyn FnMut() -> bool) -> Result<Vec<Piece>> {
        let rate = i64::from(RATE);
        let number = i64::try_from(self.0).unwrap_or(i64::MAX / (rate * SECONDS * 2));
        let margin = MARGIN_SECONDS * rate;
        let from = (number * SECONDS * rate - margin).max(0);
        let to = (number + 1) * SECONDS * rate + margin;
        let mut reader = AudioReader::open(
            source,
            AudioShape {
                format: AudioFormat {
                    sample_rate: RATE,
                    channels: 1,
                },
                speed: PlaybackSpeed::NORMAL,
            },
        )?;
        if from > 0 {
            reader.seek(MediaTime::from_samples(from, RATE))?;
        }
        let mut sound = vec![0.0; (to - from) as usize];
        let mut heard = 0;
        for portion in sound.chunks_mut(PORTION_SECONDS * RATE as usize) {
            if !go_on() {
                return Err(EngineError::Cancelled);
            }
            let read = reader.read(portion)?;
            heard += read;
            if read < portion.len() {
                // Файл кончился.
                break;
            }
        }
        sound.truncate(heard);
        let edges = edges(&sound, self, 2 * margin as usize);
        let pieces = speech::cut(&sound[edges.clone()]).into_iter();
        let pieces = pieces.map(|piece| {
            let piece = edges.start + piece.start..edges.start + piece.end;
            Piece {
                start: MediaTime::from_samples(from + piece.start as i64, RATE),
                sound: sound[piece].to_vec(),
                phrases: None,
            }
        });
        Ok(pieces.collect())
    }
}

/// Где участок начинается и кончается внутри прочитанного. Сосед ищет общую границу в тех же
/// самых отсчётах, поэтому между участками нет ни щели, ни нахлёста.
fn edges(sound: &[f32], section: Section, search: usize) -> Range<usize> {
    let start = if section.0 == 0 {
        0
    } else {
        speech::quiet_place(&sound[..search.min(sound.len())])
    };
    let full = SECONDS as usize * RATE as usize + if section.0 == 0 { search / 2 } else { search };
    let tail = (full - search).min(sound.len());
    let end = tail + speech::quiet_place(&sound[tail..]);
    start..end.max(start)
}
