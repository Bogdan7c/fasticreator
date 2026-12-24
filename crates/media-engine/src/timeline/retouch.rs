//! Что сделано с материалом клипа до монтажа: убран шум, прибавлены детали. Порядок один: шум, детали, а плавные кадры
//! рисуются уже по готовому.
use super::MediaSegment;
use crate::{
    copies::{CopyLook, CopyPart, CopyShelf},
    denoise::{CleanMark, CleanShelf, NoiseCleaning},
    detail::{DetailMark, DetailShelf, Detailing},
    time::MediaRange,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Ретушь материала.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Retouch {
    pub noise: Option<NoiseCleaning>,
    pub detail: Option<Detailing>,
}

/// То же без полок: чем один отретушированный материал отличается от другого.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RetouchMark {
    pub clean: Option<CleanMark>,
    pub detail: Option<DetailMark>,
}

/// Полки, на которых лежит отретушированное.
#[derive(Clone, Copy, Debug)]
pub struct RetouchShelves<'a> {
    pub clean: &'a CleanShelf,
    pub detail: &'a DetailShelf,
}

impl RetouchShelves<'_> {
    /// Готово ли всё для отрезка файла `used`. `refused` — с какими файлами не вышло: чистить и прибавлять детали.
    /// Их ждать незачем.
    pub fn is_ready(
        self,
        mark: RetouchMark,
        file: &Path,
        used: MediaRange,
        refused: [&[PathBuf]; 2],
    ) -> bool {
        let is_waited = |refused: &[PathBuf]| !refused.iter().any(|known| known == file);
        let [noisy, plain] = refused.map(is_waited);
        let retouch = self.retouch(RetouchMark {
            clean: mark.clean.filter(|_| noisy),
            detail: mark.detail.filter(|_| plain),
        });
        retouch.is_ready(file, used)
    }

    /// Ретушь по её описанию.
    pub fn retouch(self, mark: RetouchMark) -> Retouch {
        Retouch {
            noise: mark
                .clean
                .map(|mark| NoiseCleaning::marked(self.clean, mark)),
            detail: mark.detail.map(|mark| Detailing::marked(self.detail, mark)),
        }
    }
}

impl Retouch {
    pub fn mark(&self) -> RetouchMark {
        RetouchMark {
            clean: self.noise.as_ref().map(NoiseCleaning::mark),
            detail: self.detail.as_ref().map(Detailing::mark),
        }
    }

    /// Готово ли всё для отрезка файла `used`.
    pub(crate) fn is_ready(&self, file: &Path, used: MediaRange) -> bool {
        let clean = self.noise.as_ref().map(|noise| &noise.shelf);
        let detail = self.detail.as_ref().map(|detail| &detail.shelf);
        clean.is_none_or(|shelf| has_all(shelf, file, used))
            && detail.is_none_or(|shelf| has_all(shelf, file, used))
    }
}

fn has_all<L: CopyLook>(shelf: &CopyShelf<L>, file: &Path, used: MediaRange) -> bool {
    let parts = CopyPart::covering(file, shelf.look(), used);
    parts.iter().all(|part| shelf.has(part))
}

impl MediaSegment {
    /// Как чистить картинку от шума. `None` — не чистить.
    pub(crate) fn cleaning(&self) -> Option<&NoiseCleaning> {
        let noise = self.retouch.noise.as_ref();
        noise.filter(|noise| noise.percent > 0)
    }

    /// Какие детали прибавить. `None` — никаких.
    pub(crate) fn detailing(&self) -> Option<&Detailing> {
        let detail = self.retouch.detail.as_ref();
        detail.filter(|detail| detail.percent > 0)
    }

    /// Ретушь, от которой что-то меняется.
    pub(crate) fn retouched(&self) -> Retouch {
        Retouch {
            noise: self.cleaning().cloned(),
            detail: self.detailing().cloned(),
        }
    }
}
