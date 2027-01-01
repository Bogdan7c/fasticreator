//! Размер нарисованного: где стоят буквы, фигуры и копии клипа.
//!
//! Клип, который стоит за соседом, обязан знать размер соседа в любой момент, поэтому меряет сам документ, а движок рисует по
//! тем же числам. Буквы и копии расставляет общий с движком крейт `measure`, края фигур — `figures`: ни видеокарты, ни
//! FFmpeg замеру не нужно.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `area` | Рамка любого клипа: на своём месте, в кадре, вместе с копиями |
//! | `fit` | Рамка фигуры, которая облегает текст |
//! | `letters` | Место букв титра и слова, с которыми его набирают |
//! | `letter_memory` | Память замеров букв |
//! | `edges` | Края фигуры вместе с обводкой |
//! | `copies`, `guide`, `waves` | Стена копий, чужая фигура под ней и движения, которые идут по копиям |
mod area;
mod copies;
mod edges;
mod fit;
mod guide;
mod letter_memory;
mod letters;
mod waves;

pub use area::{
    area_on_frame, content_on_frame, drawn_area, drawn_points, graphic_area, heart_of_wall,
    laid_area, one_copy_area, place_on_frame, resting_area, untouched_area, visible_area,
};
pub use copies::{CopiesMoment, copies_look};
pub use edges::{line_on_screen, plain_sides, silhouette_of, size_on_screen};
#[cfg(test)]
pub(crate) use fit::letters_corners;
pub use fit::{fitted_area, frames_when_wrapped, shape_area, text_area};
pub use guide::{SeenShape, is_led_line};
pub use letters::{
    letters_area, letters_on_frame, letters_shift, parts_of, setting_of, squeeze_of, widest_word,
    wording_of, words_width,
};
pub use waves::waves_at;

#[cfg(test)]
mod tests;
