//! Чем одна картинка отличается от другой: по этому узнают, на той ли ещё увидели цель.
use crate::model::{
    ids::MediaId,
    project::{PictureSpot, Project},
    time::Time,
};
use document::file_stamp::ContentMark;
use std::path::Path;

/// Картинка, на которой увидели цель.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeenOn {
    pub(super) source: MediaId,
    /// Кадр файла.
    pub(super) moment: Time,
    /// Содержимое файла.
    pub(super) content: ContentMark,
}

impl SeenOn {
    /// Та, что под точкой в этом документе. `None` — каким файл был, ещё не узнали: сказать потом, тот ли он, будет нельзя.
    pub fn under(document: &Project, spot: &PictureSpot) -> Option<Self> {
        let source = document.media_source(spot.source)?;
        Some(Self {
            source: spot.source,
            moment: spot.moment,
            content: source.content_mark()?,
        })
    }

    /// Лежит ли в файле то самое содержимое. Проект подмены на диске не замечает. Диск молчит — это не «да»: посмотрят заново, и почему файл не открылся, скажет тот, кто его откроет. Ходит на диск.
    pub(super) fn is_in(&self, file: &Path) -> bool {
        self.content.is_in(file) == Some(true)
    }
}
