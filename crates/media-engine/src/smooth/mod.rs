//! Плавные кадры: картинка для моментов, на которые у файла нет своего кадра.
//!
//! На замедлении и когда у монтажа кадров больше, чем у файла, недостающие рисует нейросеть
//! ([`neural::between`]). На ускорении из настоящих и нарисованных складывается смаз, который дала бы камера с
//! длинной выдержкой. Рисовать долго, поэтому кадры лежат на диске роликами, а делает их отдельный процесс.
//!
//! Готовое ищут по моменту файла, а не по клипу: клип можно подрезать, разрезать и подвинуть, и заново
//! рисуется только то, чего ещё не было. Кадры хранят числа файла до проявки, как лёгкие копии, поэтому цвет,
//! профиль съёмки и грейд ложатся на них сами.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `wanted` | Какие моменты нужны монтажу |
//! | `shelf` | Готовые кадры на диске |
//! | `strip` | Кадры файла подряд: где склейка, где повтор, между чем рисовать |
//! | `smear` | Смаз из нескольких кадров |
//! | `make` | Нарисовать и записать |
mod make;
mod shelf;
mod smear;
mod strip;
#[cfg(test)]
mod tests;
mod wanted;

pub use make::make_smooth;
#[cfg(test)]
pub(crate) use make::paint_part;
pub use shelf::SmoothShelf;
pub use wanted::SmoothNeed;

pub(crate) use shelf::{DrawnFrame, Shown};

use crate::{
    time::{MediaTime, TICKS_PER_SECOND},
    timeline::RetouchMark,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Больше кадров глаз от настоящего смаза не отличит, а видеокарта читает их все сразу.
pub const MOST_SAMPLES: u32 = 12;
/// Во сколько раз склейка резче соседних перемен. Ноль — склеек не искать.
pub const CUT_JUMPS: std::ops::RangeInclusive<f32> = 0.0..=100.0;
/// Столько повторов подряд бывает у самых редких рисованных кадров. Дальше это уже остановка.
pub const MOST_REPEATS: u32 = 8;
/// Мельче сеть ничего не различит.
const LEAST_LOOK: u32 = 256;

/// Как искать движение. От этих чисел зависит картинка, поэтому они входят в имя готовых кадров.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SmoothLook {
    /// Длинная сторона кадра, на котором сеть ищет движение. Точки берутся с кадра в полном размере.
    pub longest: u32,
    /// Из скольких кадров складывать смаз на ускорении.
    pub samples: u32,
    /// Во сколько раз перемена должна быть резче соседних, чтобы это была склейка внутри файла. Ноль — склеек
    /// не искать.
    pub cut_jump: f32,
    /// Сколько одинаковых кадров подряд — повтор, а не остановка: так выглядят 30 кадров, сделанные из 24.
    /// Ноль — верить каждому.
    pub repeats: u32,
}

impl Default for SmoothLook {
    fn default() -> Self {
        Self {
            longest: 1920,
            samples: 8,
            cut_jump: 3.0,
            repeats: 3,
        }
    }
}

impl SmoothLook {
    /// Числа из файла настроек бывают нелепыми.
    #[must_use]
    pub fn limited(self) -> Self {
        let cut_jump = if self.cut_jump.is_finite() {
            self.cut_jump.clamp(*CUT_JUMPS.start(), *CUT_JUMPS.end())
        } else {
            Self::default().cut_jump
        };
        Self {
            longest: self.longest.max(LEAST_LOOK),
            samples: self.samples.clamp(2, MOST_SAMPLES),
            cut_jump,
            repeats: self.repeats.min(MOST_REPEATS),
        }
    }
}

/// Один кадр монтажа: какой момент файла он показывает. Времена в тиках.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Wanted {
    pub at: i64,
    /// Сколько файла проходит до следующего кадра монтажа; назад — меньше нуля.
    pub step: i64,
    /// Сколько файла видит открытый затвор. Ноль — кадр без смаза.
    pub open: i64,
}

/// Ближе этого, в тиках, моменты считаются одним и тем же: на столько они расходятся от округлений.
const SAME_MOMENT: i64 = TICKS_PER_SECOND / 20_000;

impl Wanted {
    pub(crate) const fn at(self) -> MediaTime {
        MediaTime::from_ticks(self.at)
    }

    /// Самый ранний момент файла, который видит кадр.
    const fn opens(self) -> MediaTime {
        let start = if self.open < 0 {
            self.at + self.open
        } else {
            self.at
        };
        MediaTime::from_ticks(if start < 0 { 0 } else { start })
    }

    /// Тот же ли это кадр.
    const fn is_same(self, other: Self) -> bool {
        (self.at - other.at).abs() <= SAME_MOMENT && (self.open - other.open).abs() <= SAME_MOMENT
    }

    /// Из скольких картинок складывается кадр.
    const fn pictures(self, look: SmoothLook) -> usize {
        if self.is_smeared() {
            look.samples as usize
        } else {
            1
        }
    }

    /// Складывается ли кадр из нескольких.
    pub(crate) const fn is_smeared(self) -> bool {
        self.open != 0
    }
}

/// Кадры одного файла, которые рисует один помощник.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SmoothPart {
    pub source: PathBuf,
    /// Ретушь: рисуют уже по готовому материалу.
    pub retouch: RetouchMark,
    pub look: SmoothLook,
    pub frames: Vec<Wanted>,
}
