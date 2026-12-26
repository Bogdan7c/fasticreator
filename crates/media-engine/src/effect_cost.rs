//! Сколько времени видеокарта тратит на эффект. Цену измеряет `render::trial`, а рендер по ней
//! решает, на сколько полос разрезать проход.
use crate::timeline::PixelSize;
use effect_catalog::MOST_STEPS;
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU32, time::Duration};

/// Сколько по расчёту длится одна отправка долгого прохода. Драйвер сбрасывает видеокарту после
/// двух секунд работы; двадцатикратный запас — на случай, если точки картинки стоят по-разному.
const LONGEST_SUBMISSION: Duration = Duration::from_millis(100);

/// Дешевле место памяти не стоит: иначе в одну отправку вошло бы сколько угодно непроверенных шагов.
const CHEAPEST_ITEM: f64 = 12.5;
/// Мест в одной группе вычисления.
const GROUP: u32 = 64;

/// Сколько наносекунд стоит заход каждого шага расчёта на одно место его памяти. Общей цены на все шаги мало: у шага на
/// одно-единственное место в неё входит весь запуск, и по ней большие шаги дробились бы в тысячи раз мельче нужного.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct ItemPrices([f64; MOST_STEPS]);

impl ItemPrices {
    /// Шаг `step` стоит не меньше `price`.
    pub(crate) fn learn(&mut self, step: usize, price: f64) {
        if let Some(known) = self.0.get_mut(step) {
            // Измеренное никогда не ноль: ноль значит «не меряли». А непонятное число — «очень дорого».
            let price = if price.is_finite() { price } else { f64::MAX };
            *known = known.max(price).max(CHEAPEST_ITEM);
        }
    }

    /// Самое дорогое из двух для каждого шага.
    pub(crate) fn with(self, other: Self) -> Self {
        let mut both = self;
        for (step, price) in other.0.into_iter().enumerate() {
            if price != 0.0 {
                both.learn(step, price);
            }
        }
        both
    }

    fn of(self, step: usize) -> f64 {
        let own = self.0.get(step).copied().unwrap_or_default();
        // Этот шаг в пробе не участвовал: ручки его выключали. Осторожнее считать его самым дорогим.
        let price = if own == 0.0 {
            self.0.into_iter().fold(0.0, f64::max)
        } else {
            own
        };
        // Цена могла прийти из испорченного файла.
        if price.is_finite() {
            price.max(CHEAPEST_ITEM)
        } else {
            f64::MAX
        }
    }
}

/// Цена одной точки картинки, в наносекундах.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectCost {
    /// С заводскими значениями ручек: по ней судят, пойдёт ли эффект в реальном времени.
    usual: f64,
    /// С самыми тяжёлыми значениями: по ней режут проход на полосы.
    worst: f64,
    /// Шаги расчёта: по ним его режут на отправки.
    #[serde(default)]
    items: ItemPrices,
    /// Расчёт за шестидесятую долю секунды с заводскими ручками.
    #[serde(default)]
    moment: f64,
}

impl EffectCost {
    /// Встроенные эффекты проверены заранее: рисовать их частями не нужно.
    pub const BUILT_IN: Self = Self {
        usual: 0.0,
        worst: 0.0,
        items: ItemPrices([0.0; MOST_STEPS]),
        moment: 0.0,
    };

    pub(crate) fn new(usual: f64, worst: f64) -> Self {
        Self {
            usual,
            // Замеры дрожат, и обычные значения иногда выходят дороже самых тяжёлых.
            worst: worst.max(usual),
            ..Self::BUILT_IN
        }
    }

    /// К цене рисования — цена расчёта: `items` — заходы шагов на одно место, `moment` — всё вместе за шестидесятую долю
    /// секунды.
    pub(crate) const fn counting(mut self, items: ItemPrices, moment: f64) -> Self {
        self.items = items;
        self.moment = moment;
        self
    }

    /// Сколько мест памяти шага `step` ещё войдёт в отправку, где работы уже на `spent` наносекунд. Ноль — пора отправлять.
    pub(crate) fn items_at_once(self, step: usize, spent: f64) -> u32 {
        let left = LONGEST_SUBMISSION.as_secs_f64() * 1e9 - spent;
        // Дробь за пределами `u32` приводится к его краю. В пустую отправку войдёт хотя бы одна группа.
        let fits = (left / self.items.of(step)) as u32 / GROUP * GROUP;
        if spent == 0.0 { fits.max(GROUP) } else { fits }
    }

    pub(crate) fn items_time(self, step: usize, count: u32) -> f64 {
        f64::from(count) * self.items.of(step)
    }

    /// Сколько займёт эффект на кадре такого размера с заводскими значениями ручек.
    pub fn frame_time(self, size: PixelSize) -> Duration {
        time(self.usual, size)
            + Duration::try_from_secs_f64(self.moment / 1e9).unwrap_or(Duration::MAX)
    }

    /// Цена двух эффектов, нарисованных одним проходом.
    pub(crate) fn with(self, other: Self) -> Self {
        Self {
            usual: self.usual + other.usual,
            worst: self.worst + other.worst,
            items: self.items.with(other.items),
            moment: self.moment + other.moment,
        }
    }

    /// На сколько полос резать любой проход эффекта на картинке такого размера.
    pub(crate) fn bands(self, size: PixelSize) -> NonZeroU32 {
        let longest = LONGEST_SUBMISSION.as_secs_f64();
        let bands = (time(self.worst, size).as_secs_f64() / longest).ceil();
        // Дробь за пределами u32 приводится к его краю, а ноль — к одной полосе.
        NonZeroU32::new(bands as u32).unwrap_or(NonZeroU32::MIN)
    }
}

fn time(point_cost: f64, size: PixelSize) -> Duration {
    let points = f64::from(size.width) * f64::from(size.height);
    // Цена могла прийти из испорченного файла: непонятное число значит «очень дорого».
    Duration::try_from_secs_f64(point_cost * points / 1e9).unwrap_or(Duration::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_HD: PixelSize = PixelSize {
        width: 1920,
        height: 1080,
    };

    #[test]
    fn only_long_effects_are_cut_and_every_band_is_short() {
        assert_eq!(EffectCost::BUILT_IN.bands(FULL_HD).get(), 1);
        // 5 нс на точку — 10 мс на кадр.
        assert_eq!(EffectCost::new(5.0, 5.0).bands(FULL_HD).get(), 1);
        // 1000 нс — около двух секунд на кадр.
        let heavy = EffectCost::new(5.0, 1000.0);
        assert_eq!(heavy.bands(FULL_HD).get(), 21);
        assert_eq!(heavy.with(heavy).bands(FULL_HD).get(), 42);
        assert!(heavy.frame_time(FULL_HD) < Duration::from_millis(11));
        for broken in [f64::NAN, f64::INFINITY, -1.0] {
            let cost = EffectCost {
                usual: 1.0,
                worst: broken,
                ..EffectCost::BUILT_IN
            };
            assert_eq!(cost.bands(FULL_HD).get(), u32::MAX, "{broken}");
        }
    }

    /// Отправка не длиннее положенного, а самый дорогой шаг всё равно движется — по одной группе.
    #[test]
    fn steps_are_sent_in_short_portions() {
        let plain = EffectCost::BUILT_IN;
        assert_eq!(plain.items_at_once(0, 0.0), 8_000_000);
        assert_eq!(plain.items_at_once(0, plain.items_time(0, 8_000_000)), 0);
        let heavy = plain.counting(prices(&[1e6]), 0.0);
        assert_eq!(heavy.items_at_once(0, 0.0), 64);
        assert_eq!(heavy.items_at_once(0, heavy.items_time(0, 64)), 0);
        for broken in [f64::NAN, f64::INFINITY] {
            let learned = plain.counting(prices(&[broken]), 0.0);
            assert_eq!(learned.items_at_once(0, 0.0), 64);
            let read = plain.counting(ItemPrices([broken; MOST_STEPS]), 0.0);
            assert_eq!(read.items_at_once(0, 0.0), 64);
        }
        let slow = plain.counting(prices(&[20.0]), 5e6);
        assert_eq!(slow.frame_time(FULL_HD), Duration::from_millis(5));
    }

    fn prices(items: &[f64]) -> ItemPrices {
        let mut prices = ItemPrices::default();
        for (step, price) in items.iter().enumerate() {
            prices.learn(step, *price);
        }
        prices
    }

    /// Дорогой запуск шага на одно место не дробит соседний большой шаг, а шаг без замера считается самым дорогим.
    #[test]
    fn every_step_has_its_own_price() {
        let cost = EffectCost::BUILT_IN.counting(prices(&[5000.0, 13.0]), 0.0);
        assert!(cost.items_at_once(1, 0.0) > 300 * cost.items_at_once(0, 0.0));
        assert_eq!(cost.items_at_once(2, 0.0), cost.items_at_once(0, 0.0));
        let both = cost.with(EffectCost::BUILT_IN.counting(prices(&[20.0, 9000.0]), 0.0));
        assert_eq!(both.items_time(0, 1), 5000.0);
        assert_eq!(both.items_time(1, 1), 9000.0);
    }
}
