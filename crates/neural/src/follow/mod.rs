//! Найти предмет в кадре и держать его дальше: сеть EdgeTAM (Meta, Apache-2.0).
//!
//! Кадр сжимается в квадрат, у настоящей модели 1024 × 1024. На первом сети показывают рамку, на следующих она
//! узнаёт предмет сама: помнит первый кадр, шесть последних и приметы ещё пятнадцати.
//!
//! | Часть | Чем занята |
//! |---|---|
//! | `image` | Увидеть кадр: точки → признаки трёх размеров |
//! | `recall` | Вспомнить: признаки кадра смотрят в память о предмете |
//! | `decide` | Решить, где предмет, и видно ли его |
//! | `remember` | Запомнить кадр вместе с найденным предметом |
//! | `places` | Таблицы, по которым сеть отличает место от места |
//! | `sizes` | Размеры, вычитанные из весов |
//! | `hint` | Рамка и точки, которыми человек показал предмет |
//! | `question` | Подсказка или «тот же предмет» — на языке сети |
//! | `pick` | Что лежит под точкой кадра: для подсветки под мышью |
//! | `run` | Связать части и хранить память между кадрами |
//! | `lookout` | Кадр из видеопамяти как задание общей очереди |
//! | `silhouette` | Очертания предмета битами |
mod decide;
mod hint;
mod image;
mod lookout;
mod model;
mod pick;
mod places;
mod question;
mod recall;
mod remember;
mod run;
mod silhouette;
mod sizes;

pub use hint::{Clue, Hint, MOST_CLUES, Reading, Side};
pub use lookout::{Look, Lookout};
pub use model::FollowModel;
pub use pick::{Cutout, StudiedPicture};
pub use run::{Follower, GivenShape, Prompt, Verdict};
pub use silhouette::{Extent, Silhouette};

/// Файл модели в её папке, под именем с Hugging Face.
pub const FILES: [&str; 1] = ["model.safetensors"];

#[cfg(test)]
mod tests;
