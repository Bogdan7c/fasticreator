//! Детали: больше точек и чёткости, чем снял оригинал. 720p в 4K, старое или пережатое видео, кадр под сильный кроп.
//!
//! Фактуру дорисовывает нейросеть ([`neural::detail`]) по одному кадру за раз, поэтому между кадрами нарисованное
//! дрожит. Дрожь убирают по соседним кадрам, как шум. Общий цвет остаётся у исходника.
//!
//! Улучшается файл, а не клип: кадрировать, крутить и приближать можно потом сколько угодно, заново считать не надо.
//! Работа идёт впрок, и лежит улучшенный материал как чистый: числа файла хранятся до проявки.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `make` | Прочитать кадры подряд, улучшить и записать |
#[cfg(test)]
mod film_tests;
mod make;

pub use make::make_detailed;

use crate::{
    copies::{CopyLook, CopyNeed, CopyPart, CopyShelf},
    denoise::{CleanMark, CleanPart, LONGEST_SIDE, NEIGHBOURS, NoiseLook},
    render::fitted,
    time::{MediaRange, MediaTime, TICKS_PER_SECOND},
    timeline::{MediaSegment, PixelSize, Timeline},
};
use neural::detail::DetailNetwork;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// По скольким соседям успокаивать дрожь. Ноль — не успокаивать.
pub const CALM: RangeInclusive<u32> = 0..=*NEIGHBOURS.end();
/// Какой бывает длинная сторона готового кадра. Больше кодеры видеокарт не берут.
pub const LONGEST: RangeInclusive<u32> = 1280..=LONGEST_SIDE;

/// Во сколько раз больше станет кадр.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailSize {
    /// Размер прежний, картинка чётче.
    Same,
    #[default]
    Double,
    Quadruple,
}

impl DetailSize {
    pub const ALL: [Self; 3] = [Self::Same, Self::Double, Self::Quadruple];

    const fn times(self) -> u32 {
        match self {
            Self::Same => 1,
            Self::Double => 2,
            Self::Quadruple => 4,
        }
    }
}

/// Скорость против правдивости.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailQuality {
    #[default]
    Fast,
    /// Фактура правдивее, а считать раз в пятнадцать дольше.
    Best,
}

impl DetailQuality {
    pub const ALL: [Self; 2] = [Self::Fast, Self::Best];
}

/// Какими сделать кадры. От этих чисел зависит картинка, поэтому они входят в имя готового материала.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DetailLook {
    pub size: DetailSize,
    pub quality: DetailQuality,
    /// По скольким соседям с каждой стороны успокаивать дрожь.
    pub calm: u32,
    /// Длиннее этого готовый кадр не станет. Сам файл от этого не уменьшится.
    pub longest: u32,
    /// Чистка шума: улучшают уже чистый материал, иначе сеть нарисует фактуру из зерна.
    pub clean: Option<CleanMark>,
}

/// Полка улучшенного материала.
pub type DetailShelf = CopyShelf<DetailLook>;
/// Кусок улучшенного материала.
pub type DetailPart = CopyPart<DetailLook>;
impl DetailPart {
    /// Чистый материал, по которому делают этот кусок. Чистить не просили — пусто.
    pub fn made_from(&self) -> Vec<CleanPart> {
        let clean = self.look.clean;
        clean.map_or_else(Vec::new, |mark| {
            CleanPart::covering(&self.source, mark.look, self.span())
        })
    }
}

/// Куски, которых ждёт один клип.
pub type DetailNeed = CopyNeed<DetailLook>;

impl CopyLook for DetailLook {
    // Кадр стоит секунду, а то и пятнадцать: длинный кусок пришлось бы ждать минутами и так же терять.
    const PART: MediaTime = MediaTime::from_ticks(TICKS_PER_SECOND);
    const VERSION: u32 = 1;

    fn numbers(self) -> Vec<u32> {
        let mut numbers = vec![
            self.size as u32,
            self.quality as u32,
            self.calm,
            self.longest,
        ];
        if let Some(clean) = self.clean {
            // Чистить стали иначе — и улучшать надо заново.
            numbers.extend([
                NoiseLook::VERSION,
                clean.look.neighbours,
                clean.percent.into(),
            ]);
        }
        numbers
    }
}

impl Default for DetailLook {
    fn default() -> Self {
        Self {
            size: DetailSize::default(),
            quality: DetailQuality::default(),
            // С двумя соседями дрожь такая же, как у настоящего видео, а каждый следующий стоит ещё двух кадров сети на
            // кусок.
            calm: 2,
            longest: LONGEST_SIDE,
            clean: None,
        }
    }
}

impl DetailLook {
    /// Числа из файла настроек бывают нелепыми.
    #[must_use]
    pub fn limited(self) -> Self {
        Self {
            calm: self.calm.min(*CALM.end()),
            longest: self.longest.clamp(*LONGEST.start(), *LONGEST.end()),
            ..self
        }
    }

    /// Размер готовых кадров.
    pub fn target(self, original: PixelSize) -> PixelSize {
        let times = self.size.times();
        let large = PixelSize {
            width: original.width.saturating_mul(times),
            height: original.height.saturating_mul(times),
        };
        // Предел касается только прибавленного: крупный файл из-за него мельче не станет.
        let own = original.width.max(original.height).min(LONGEST_SIDE);
        fitted(large, self.longest.max(own))
    }

    /// Сколько труда стоит один кусок: миллион точек самой лёгкой сети — единица. По времени одной работы так узнают,
    /// сколько займёт другая. `frame_rate` — кадров в секунде файла.
    pub fn effort(self, original: PixelSize, frame_rate: f64) -> f64 {
        // Чтобы успокоить крайние кадры куска, рисуют и их соседей снаружи.
        let frames =
            <Self as CopyLook>::PART.as_secs_f64() * frame_rate + 2.0 * f64::from(self.calm);
        frames * self.frame_effort(original)
    }

    fn frame_effort(self, original: PixelSize) -> f64 {
        let fed = self.fed(original);
        let megapixels = f64::from(fed.width) * f64::from(fed.height) / 1e6;
        // Во сколько раз одна сеть тяжелее другой, зависит от её устройства, а не от вкуса: это замеры на 720p и 1080p.
        let weight = match self.network(original) {
            DetailNetwork::Small => 1.0,
            DetailNetwork::Fast => 1.9,
            DetailNetwork::Best => 14.5,
        };
        megapixels * weight
    }

    /// Какого размера кадр показать сети. Она всегда увеличивает хотя бы вдвое: нарисованное при том же размере съело бы
    /// обратное уменьшение. Поэтому крупный кадр сначала уменьшают, и сеть рисует его мелочь заново. Так мыльный и
    /// пережатый кадр становится резким, как настоящий, а считается это вчетверо быстрее.
    pub(crate) fn fed(self, original: PixelSize) -> PixelSize {
        let target = self.target(original);
        fitted(original, target.width.max(target.height).div_ceil(2))
    }

    /// Сеть для кадров такого размера. Сеть, учённая увеличивать вдвое, правдивее и легче, поэтому вчетверо зовут,
    /// только когда двух раз не хватает.
    fn network(self, original: PixelSize) -> DetailNetwork {
        let is_enough = self.target(original).width <= original.width.saturating_mul(2);
        match self.quality {
            DetailQuality::Best => DetailNetwork::Best,
            DetailQuality::Fast if is_enough => DetailNetwork::Small,
            DetailQuality::Fast => DetailNetwork::Fast,
        }
    }
}

/// Детали картинки клипа.
#[derive(Clone, Debug, PartialEq)]
pub struct Detailing {
    /// Где лежит улучшенный материал и как его делали.
    pub shelf: DetailShelf,
    /// Сколько от улучшенного взять, в процентах: остальное — прежняя картинка.
    pub percent: u8,
}

/// То же без полки.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DetailMark {
    pub look: DetailLook,
    pub percent: u8,
}

impl Detailing {
    pub const fn mark(&self) -> DetailMark {
        DetailMark {
            look: self.shelf.look(),
            percent: self.percent,
        }
    }

    pub fn marked(shelf: &DetailShelf, mark: DetailMark) -> Self {
        Self {
            shelf: shelf.with_look(mark.look),
            percent: mark.percent,
        }
    }
}

impl Timeline {
    /// Что надо улучшить, чтобы показать отрезок `span`.
    pub fn footage_to_detail(&self, span: MediaRange) -> Vec<DetailNeed> {
        self.footage_to_copy(span, &|segment: &MediaSegment| {
            Some(segment.detailing()?.shelf.look())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn size(width: u32, height: u32) -> PixelSize {
        PixelSize { width, height }
    }

    #[test]
    fn the_frame_grows_up_to_the_limit_and_never_shrinks() {
        let look = |times, longest| DetailLook {
            size: times,
            longest,
            ..DetailLook::default()
        };
        let hd = size(1920, 1080);
        assert_eq!(look(DetailSize::Double, 3840).target(hd), size(3840, 2160));
        // Вчетверо не помещается: выходит вдвое, и берётся сеть для двух раз.
        let four = look(DetailSize::Quadruple, 3840);
        assert_eq!(four.target(hd), size(3840, 2160));
        assert_eq!(four.network(hd), DetailNetwork::Small);
        assert_eq!(four.network(size(640, 360)), DetailNetwork::Fast);
        // Предел меньше самого файла его не уменьшает.
        assert_eq!(look(DetailSize::Double, 1280).target(hd), hd);
        assert_eq!(look(DetailSize::Same, 3840).target(hd), hd);
        assert_eq!(
            look(DetailSize::Double, 3840).target(size(7680, 4320)),
            size(3840, 2160)
        );
    }

    /// По времени быстрой сети обещают время точной.
    #[test]
    fn the_best_network_costs_much_more_and_bigger_files_cost_more() {
        let best = DetailLook {
            quality: DetailQuality::Best,
            ..DetailLook::default()
        };
        let hd = size(1280, 720);
        let ratio = best.effort(hd, 30.0) / DetailLook::default().effort(hd, 30.0);
        assert!((10.0..20.0).contains(&ratio), "{ratio}");
        let full = DetailLook::default().effort(size(1920, 1080), 30.0);
        // При прежнем размере сеть видит кадр уменьшенным вдвое.
        let same = DetailLook {
            size: DetailSize::Same,
            ..DetailLook::default()
        };
        assert_eq!(same.fed(size(1920, 1080)), size(960, 540));
        assert_eq!(best.fed(hd), hd);
        assert!((full / same.effort(size(1920, 1080), 30.0) - 4.0).abs() < 0.01);
        assert!((full / DetailLook::default().effort(hd, 30.0) - 2.25).abs() < 0.01);
    }

    #[test]
    fn silly_numbers_are_limited_and_noise_cleaning_makes_another_copy() {
        let silly = DetailLook {
            calm: 900,
            longest: 7,
            ..DetailLook::default()
        };
        let limited = silly.limited();
        assert_eq!(
            (limited.calm, limited.longest),
            (*CALM.end(), *LONGEST.start())
        );
        let cleaned = DetailLook {
            clean: Some(CleanMark {
                look: NoiseLook::default(),
                percent: 100,
            }),
            ..limited
        };
        assert_ne!(cleaned.numbers(), limited.numbers());
    }
}
