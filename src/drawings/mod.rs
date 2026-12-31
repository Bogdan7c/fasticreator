//! Рисунки из файлов SVG: чтение и перевод в фигуры редактора.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `convert` | Детали файла становятся фигурами с ручками |
//! | `gradient` | Градиент файла ложится на ручки фигуры |
//!
//! Сам файл читает и ждёт его перемен служба `drawing.refresh`.
mod convert;
mod gradient;

pub(crate) use convert::ReadDrawing;
pub(crate) use svg_picture::{Skipped, SpareFonts};

/// Чем набирать надписи: шрифтом самого редактора и тем, что человек добавил в `folder`.
pub(crate) fn fonts_with(folder: Option<std::path::PathBuf>) -> SpareFonts {
    SpareFonts {
        spare: lettering::DEFAULT_FONT,
        // В файлах наш шрифт зовут без слова «Variable».
        names: &["Inter"],
        folder,
    }
}

/// Всё, чего в графику не берут, и под каким именем об этом говорят программам.
const SKIPPED: [(Skipped, &str); 9] = [
    (Skipped::Text, "text"),
    (Skipped::Pictures, "pictures"),
    (Skipped::Effects, "effects"),
    (Skipped::Masks, "masks"),
    (Skipped::Patterns, "patterns"),
    (Skipped::Gradients, "gradients"),
    (Skipped::Blending, "blending"),
    (Skipped::Movement, "movement"),
    (Skipped::Scripts, "scripts"),
];

pub(crate) fn skipped_name(skipped: Skipped) -> &'static str {
    let mut all = SKIPPED.iter();
    all.find(|(own, _)| *own == skipped)
        .map_or("other", |(_, name)| name)
}

pub(crate) fn skipped_named(name: &str) -> Option<Skipped> {
    let mut all = SKIPPED.iter();
    all.find(|(_, own)| *own == name).map(|(own, _)| *own)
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
