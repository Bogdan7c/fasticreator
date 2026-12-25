//! Рисунки из файлов SVG: чтение, перевод в фигуры редактора и слежение за самими файлами.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `convert` | Детали файла становятся фигурами с ручками |
//! | `gradient` | Градиент файла ложится на ручки фигуры |
//! | `watch` | Поток, который читает файлы и замечает, что они изменились |
mod convert;
mod gradient;
mod watch;

pub(crate) use convert::ReadDrawing;
pub(crate) use svg_picture::{Skipped, SpareFonts};
pub(crate) use watch::{DrawingNews, DrawingWatch, Wanted};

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
