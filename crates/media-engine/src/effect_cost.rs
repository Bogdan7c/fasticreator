//! Сколько времени видеокарта тратит на эффект. Цену измеряет `render::trial`, а рендер по ней
//! решает, на сколько полос разрезать проход.
use crate::timeline::PixelSize;
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU32, time::Duration};

/// Сколько по расчёту длится одна отправка долгого прохода. Драйвер сбрасывает видеокарту после
/// двух секунд работы; двадцатикратный запас — на случай, если точки картинки стоят по-разному.
const LONGEST_SUBMISSION: Duration = Duration::from_millis(100);

/// Дешевле место памяти не стоит: иначе в одну отправку вошло бы сколько угодно непроверенных шагов.
const CHEAPEST_ITEM: f64 = 12.5;
/// Мест в одной группе вычисления.
const GROUP: u32 = 64;

/// Цена одной точки картинки, в наносекундах.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectCost {
    /// С заводскими значениями ручек: по ней судят, пойдёт ли эффект в реальном времени.
    usual: f64,
    /// С самыми тяжёлыми значениями: по ней режут проход на полосы.
    worst: f64,
    /// Один заход шага расчёта на одно место памяти, самый тяжёлый: по нему режут шаги на отправки.
    #[serde(default)]
    item: f64,
    /// Расчёт за шестидесятую долю секунды с заводскими ручками.
    #[serde(default)]
    moment: f64,
}

impl EffectCost {
    /// Встроенные эффекты проверены заранее: рисовать их частями не нужно.
    pub const BUILT_IN: Self = Self {
        usual: 0.0,
        worst: 0.0,
        item: 0.0,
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

    /// К цене рисования — цена расчёта: `item` — самый тяжёлый заход на одно место, `moment` — всё вместе за шестидесятую
    /// долю секунды.
    pub(crate) const fn counting(mut self, item: f64, moment: f64) -> Self {
        self.item = item;
        self.moment = moment;
        self
    }

    /// Сколько мест памяти ещё войдёт в отправку, где работы уже на `spent` наносекунд. Ноль — пора отправлять.
    pub(crate) fn items_at_once(self, spent: f64) -> u32 {
        let left = LONGEST_SUBMISSION.as_secs_f64() * 1e9 - spent;
        // Дробь за пределами `u32` приводится к его краю. В пустую отправку войдёт хотя бы одна группа.
        let fits = (left / self.item_cost()) as u32 / GROUP * GROUP;
        if spent == 0.0 { fits.max(GROUP) } else { fits }
    }

    pub(crate) fn items_time(self, count: u32) -> f64 {
        f64::from(count) * self.item_cost()
    }

    fn item_cost(self) -> f64 {
        if self.item.is_finite() {
            self.item.max(CHEAPEST_ITEM)
        } else {
            f64::MAX
        }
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
            item: self.item.max(other.item),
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
        assert_eq!(plain.items_at_once(0.0), 8_000_000);
        assert_eq!(plain.items_at_once(plain.items_time(8_000_000)), 0);
        let heavy = plain.counting(1e6, 0.0);
        assert_eq!(heavy.items_at_once(0.0), 64);
        assert_eq!(heavy.items_at_once(heavy.items_time(64)), 0);
        for broken in [f64::NAN, f64::INFINITY] {
            assert_eq!(plain.counting(broken, 0.0).items_at_once(0.0), 64);
        }
        let slow = plain.counting(20.0, 5e6);
        assert_eq!(slow.frame_time(FULL_HD), Duration::from_millis(5));
    }
}
