//! Чистка шума: картинка, на которой матрица, а не свет, нарисовала зерно и цветные пятна.
//!
//! Шум в каждом кадре свой, а предмет один и тот же. Поэтому соседние кадры сдвигают по движению и складывают там, где
//! они совпали, а остаток убирают по похожим точкам того же кадра. Насколько силён шум, меряется по самому ролику:
//! ручка нужна, только чтобы вернуть часть зерна.
//!
//! Работа идёт впрок: чистый материал лежит на диске, как лёгкая копия, только в полном размере. Числа файла хранятся до
//! проявки, поэтому цвет, профиль съёмки и грейд ложатся на него так же, как на оригинал.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `cleaner` | Чистит один кадр на видеокарте |
//! | `curve` | Сколько шума при какой яркости |
//! | `wanted` | Что надо вычистить монтажу |
//! | `make` | Прочитать кадры подряд, вычистить и записать |
mod cleaner;
mod curve;
#[cfg(test)]
mod film_tests;
mod make;
#[cfg(test)]
mod tests;
mod wanted;

#[cfg(test)]
pub(crate) use make::clean_part;
pub use make::make_clean;
pub(crate) use make::{Developer, LONGEST_SIDE, print_part};
pub use wanted::{CleanMark, CleanNeed, NoiseCleaning};

use crate::{
    copies::{CopyLook, CopyPart, CopyShelf},
    time::{MediaTime, TICKS_PER_SECOND},
};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// С одного соседа с каждой стороны толк уже есть, а дальше шести предмет успевает измениться.
pub const NEIGHBOURS: RangeInclusive<u32> = 1..=6;

/// Как чистить. От этих чисел зависит картинка, поэтому они входят в имя готового материала.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NoiseLook {
    /// Сколько кадров смотреть с каждой стороны. Больше — чище и дольше.
    pub neighbours: u32,
}

/// Полка чистого материала.
pub type CleanShelf = CopyShelf<NoiseLook>;
/// Кусок чистого материала.
pub type CleanPart = CopyPart<NoiseLook>;

impl CopyLook for NoiseLook {
    const PART: MediaTime = MediaTime::from_ticks(4 * TICKS_PER_SECOND);
    const VERSION: u32 = 1;

    fn numbers(self) -> Vec<u32> {
        vec![self.neighbours]
    }
}

impl Default for NoiseLook {
    fn default() -> Self {
        Self { neighbours: 5 }
    }
}

impl NoiseLook {
    /// Числа из файла настроек бывают нелепыми.
    #[must_use]
    pub fn limited(self) -> Self {
        Self {
            neighbours: self
                .neighbours
                .clamp(*NEIGHBOURS.start(), *NEIGHBOURS.end()),
        }
    }
}
