//! Прокси: лёгкие копии файлов, которые компьютер разбирает с трудом.
//!
//! Копия хранит числа исходника до проявки, поэтому цвет, профиль камеры и грейд ложатся на неё так
//! же, как на оригинал. Файл делится на куски по десять секунд: готовятся только те, что есть в
//! монтаже, и каждый начинает работать, как только лёг на диск.
//!
//! О прокси знает один проигрыватель. Экспорт, проверка по исходникам и готовые кадры всегда
//! читают оригинал.
mod make;
#[cfg(test)]
pub(crate) mod tests;

pub use crate::copies::file_mark;
#[cfg(test)]
pub(crate) use make::proxy_part;
pub use make::{FilePace, file_pace, make_proxy};

use crate::{
    copies::{CopyLook, CopyPart, CopyShelf},
    time::{MediaRange, MediaTime, TICKS_PER_SECOND},
    timeline::{Material, PixelSize, Timeline, VisualContent},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Полка лёгких копий одного размера.
pub type ProxyShelf = CopyShelf<ProxyScale>;
/// Кусок лёгкой копии.
pub type ProxyPart = CopyPart<ProxyScale>;

/// Размер копии. Пропорции кадра всегда те же, и больше самого файла копия не бывает.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyScale {
    /// Доля исходника.
    Share {
        /// Во сколько раз сторона короче. Единица — тот же размер, меняется только формат.
        divisor: u32,
        /// Но длинная сторона не короче этого.
        least_side: u32,
    },
    /// Длинная сторона ровно такая: 640 — это 640 × 360, а у снятого стоя 360 × 640.
    LongSide(u32),
}

impl ProxyScale {
    /// Размер копии. Стороны чётные: других кодер не берёт.
    pub fn of(self, original: PixelSize) -> PixelSize {
        let longest = original.width.max(original.height).max(1);
        let wanted = match self {
            Self::Share {
                divisor,
                least_side,
            } => (longest / divisor.max(1)).max(least_side.min(longest)),
            Self::LongSide(side) => side.min(longest),
        };
        let side = |side: u32| {
            let exact = f64::from(side) * f64::from(wanted) / f64::from(longest);
            ((exact / 2.0).round() as u32 * 2).max(2)
        };
        PixelSize {
            width: side(original.width),
            height: side(original.height),
        }
    }
}

impl CopyLook for ProxyScale {
    const PART: MediaTime = MediaTime::from_ticks(10 * TICKS_PER_SECOND);
    const VERSION: u32 = 2;

    fn numbers(self) -> Vec<u32> {
        match self {
            Self::Share {
                divisor,
                least_side,
            } => vec![divisor, least_side],
            // Доли с нулём не бывает, поэтому имена не совпадут.
            Self::LongSide(side) => vec![0, side],
        }
    }
}

/// Место файла, которое показывает монтаж.
#[derive(Clone, Debug, PartialEq)]
pub struct UsedFootage {
    pub source: PathBuf,
    pub range: MediaRange,
    /// Сколько секунд файла проходит за секунду монтажа.
    pub speed: f64,
    /// Где в монтаже это видно: ближнее к плейхеду нужнее. У содержимого составных клипов здесь
    /// место самого составного клипа.
    pub shown: MediaRange,
}

impl Timeline {
    /// Файлы, из которых сложена картинка, вместе с содержимым составных клипов.
    pub fn footage(&self) -> Vec<UsedFootage> {
        let mut used = Vec::new();
        self.collect_footage(None, &mut used);
        used
    }

    fn collect_footage(&self, outer: Option<MediaRange>, used: &mut Vec<UsedFootage>) {
        for clip in self
            .drawn_tracks()
            .into_iter()
            .flat_map(|track| &track.clips)
        {
            let VisualContent::Media(segment) = &clip.content else {
                continue;
            };
            let shown = outer.unwrap_or(clip.range);
            match &segment.material {
                Material::Montage(inner) => inner.collect_footage(Some(shown), used),
                Material::Silence => {}
                Material::File(source) => {
                    // Скорость знака внутри клипа не меняет, поэтому крайние кадры стоят на краях.
                    let [one, other] = [MediaTime::ZERO, clip.range.duration()]
                        .map(|offset| segment.source_time(offset).max(MediaTime::ZERO));
                    let range = MediaRange::new(one.min(other), one.max(other));
                    let length = clip.range.duration().as_secs_f64();
                    used.push(UsedFootage {
                        source: source.clone(),
                        range,
                        speed: range.duration().as_secs_f64() / length.max(f64::MIN_POSITIVE),
                        shown,
                    });
                }
            }
        }
    }
}
