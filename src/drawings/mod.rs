//! Рисунки из файлов SVG: чтение, перевод в фигуры редактора и слежение за самими файлами.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `convert` | Детали файла становятся фигурами с ручками |
//! | `gradient` | Градиент файла ложится на ручки фигуры |
//!
//! Файлы читает и ждёт их перемен общий поток [`crate::file_watch`].
mod convert;
mod gradient;

use crate::file_watch::FileWatch;
pub(crate) use convert::ReadDrawing;
use media_engine::playback::Wake;
use std::time::Duration;
pub(crate) use svg_picture::{Skipped, SpareFonts};

pub(crate) type DrawingWatch<Asked> = FileWatch<ReadDrawing, Asked>;

/// Поток, который читает рисунки. `fonts` — чем набирать надписи.
pub(crate) fn start_watch<Asked: Send + 'static>(
    every: Duration,
    fonts: SpareFonts,
    wake: Wake,
) -> std::io::Result<DrawingWatch<Asked>> {
    FileWatch::start("drawings", every, wake, move |path, content| {
        ReadDrawing::read(path, content, &fonts).map_err(|error| error.to_string())
    })
}

/// Чем набирать надписи: шрифтом самого редактора и тем, что человек добавил в `folder`.
pub(crate) fn fonts_with(folder: Option<std::path::PathBuf>) -> SpareFonts {
    SpareFonts {
        spare: lettering::DEFAULT_FONT,
        // В файлах наш шрифт зовут без слова «Variable».
        names: &["Inter"],
        folder,
    }
}

/// Расширения файлов, которые становятся графикой.
pub(crate) const EXTENSIONS: [&str; 2] = ["svg", "svgz"];

/// Рисунок ли это, судя по имени файла.
pub(crate) fn is_drawing(path: &std::path::Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.is_some_and(|own| {
        EXTENSIONS
            .iter()
            .any(|known| own.eq_ignore_ascii_case(known))
    })
}

#[cfg(test)]
mod tests;
