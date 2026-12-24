//! Файл кадр за кадром в одну сторону от кадра, где показали предмет.
use crate::{
    error::{EngineError, Result},
    render::study::{StudyDirection, StudyFit, StudyReader},
    time::{MediaRange, MediaTime},
    timeline::{Cutout, PixelSize},
};
use gpu::{Gpu, Texture};

/// Кадр и отрезок файла, когда он виден. `None` в конце — до конца файла.
pub(super) struct Shown {
    pub(super) picture: Texture,
    pub(super) from: MediaTime,
    pub(super) until: Option<MediaTime>,
}

pub(super) struct Walk {
    reader: StudyReader,
    direction: StudyDirection,
    start: MediaTime,
    /// Начало прошлого кадра и момент сразу за ним.
    last: Option<(MediaTime, Option<MediaTime>)>,
}

impl Walk {
    /// Первым будет кадр, на котором показали предмет: с него начинают обе стороны.
    pub(super) fn open(
        gpu: &Gpu,
        cutout: &Cutout,
        direction: StudyDirection,
        fit: StudyFit,
    ) -> Result<Self> {
        let reader = StudyReader::open(
            gpu.clone(),
            cutout.source.clone(),
            cutout.profile,
            direction,
            cutout.at,
            fit,
        )?;
        Ok(Self {
            reader: reader.ok_or(EngineError::NothingToTrack)?,
            direction,
            start: cutout.at,
            last: None,
        })
    }

    pub(super) fn size(&self) -> PixelSize {
        self.reader.size()
    }

    /// Следующий кадр. `None` — в эту сторону файл кончился.
    pub(super) fn next(&mut self) -> Result<Option<Shown>> {
        let at = match (self.last, self.direction) {
            (None, _) => Some(self.start),
            (Some((_, until)), StudyDirection::Later) => until,
            (Some((from, _)), StudyDirection::Earlier) => {
                Some(from.saturating_sub(MediaTime::from_ticks(1)))
                    .filter(|at| *at >= MediaTime::ZERO)
            }
        };
        let Some(at) = at else {
            return Ok(None);
        };
        let Some(frame) = self.reader.frame(at)? else {
            return Ok(None);
        };
        // Читатель удерживает крайний кадр: тот же самый значит, что других нет.
        if self.last.is_some_and(|(from, _)| from == frame.from) {
            return Ok(None);
        }
        // Назад кадр кончается там, где начинается уже показанный.
        let until = match (self.direction, self.last) {
            (StudyDirection::Earlier, Some((from, _))) => Some(from),
            _ => frame.until,
        };
        self.last = Some((frame.from, until));
        Ok(Some(Shown {
            picture: frame.picture,
            from: frame.from,
            until,
        }))
    }
}

/// Часть отрезка, которую проходит эта сторона. Кадр, где показали предмет, всегда в части «вперёд».
/// `None` — идти туда незачем.
pub(super) fn part(
    at: MediaTime,
    span: MediaRange,
    direction: StudyDirection,
) -> Option<MediaRange> {
    match direction {
        StudyDirection::Later => {
            let next = MediaTime::from_ticks(at.ticks().saturating_add(1));
            Some(MediaRange::new(at, span.end.max(next)))
        }
        StudyDirection::Earlier => (span.start < at).then_some(MediaRange::new(span.start, at)),
    }
}
