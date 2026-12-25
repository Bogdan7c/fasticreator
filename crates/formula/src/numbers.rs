//! Счёт, одинаковый на любом процессоре.
//!
//! Стандартные `sin` и `exp` на разных системах отвечают по-разному, поэтому здесь они собраны из сложения,
//! умножения и сравнения: их ответ задан стандартом до последнего бита. Те же действия записаны на WGSL в
//! [`crate::wgsl`]; менять их можно только вместе.
//!
//! «Не числа» и бесконечности нет: у каждого действия есть ответ при любых входах.
//!
//! Одно видеокарте разрешено: промежуточное число мельче `f32::MIN_POSITIVE` (это 38 нулей после запятой) она
//! считает нулём. На вид это не влияет, но сравнивать с нулём такие числа нельзя ни там, ни тут.
use std::f32::consts::{FRAC_1_PI, FRAC_PI_2, LN_2, LOG2_E, PI};

/// Дальше этого у `f32` дробной части не остаётся.
const ALL_WHOLE: f32 = 4_194_304.0;

/// Округление вниз без обращения к системе: число прижимают к целым большим слагаемым.
#[inline(always)]
pub(crate) fn floor(value: f32) -> f32 {
    const PRESS: f32 = 12_582_912.0;
    let near = (value + PRESS) - PRESS;
    let low = if near > value { near - 1.0 } else { near };
    if value.abs() < ALL_WHOLE { low } else { value }
}

/// Угол сводят к отрезку вокруг нуля, вычитая число пи тремя кусками: так не теряются младшие знаки.
/// У огромного угла дробной части нет, и волны в нём уже не различить: ответ — ноль.
#[inline(always)]
pub(crate) fn sin(angle: f32) -> f32 {
    let half_turns = floor(angle * FRAC_1_PI + 0.5);
    let near = ((angle - half_turns * 3.140_625) - half_turns * 9.670_257_6e-4)
        - half_turns * 6.277_114e-7;
    let square = near * near;
    let series = 0.008_333_331
        + square * (-1.984_087_4e-4 + square * (2.752_556_2e-6 + square * -2.388_985_9e-8));
    let value = near + near * square * (-0.166_666_67 + square * series);
    let is_odd = half_turns - 2.0 * floor(half_turns * 0.5);
    let answer = value * (1.0 - 2.0 * is_odd);
    if angle.abs() < ALL_WHOLE { answer } else { 0.0 }
}

#[inline(always)]
pub(crate) fn exp(power: f32) -> f32 {
    // Дальше ответ уже не помещается в `f32`.
    let power = if power < -87.0 { -87.0 } else { power };
    let power = if power > 88.0 { 88.0 } else { power };
    let doublings = floor(power * LOG2_E + 0.5);
    let near = (power - doublings * 0.693_359_4) - doublings * -2.121_944_4e-4;
    let part = 1.0
        + near
            * (1.0
                + near * (0.5 + near * (0.166_666_67 + near * (0.041_666_485 + near * 0.008_333))));
    part * f32::from_bits(((doublings as i32 + 127) as u32) << 23)
}

/// Логарифм нуля и отрицательного — ноль.
#[inline(always)]
pub(crate) fn ln(value: f32) -> f32 {
    let safe = if value > f32::MIN_POSITIVE {
        value
    } else {
        f32::MIN_POSITIVE
    };
    let bits = safe.to_bits();
    let part = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
    let doublings = ((bits >> 23) as i32 - 127) as f32;
    let is_far = part > std::f32::consts::SQRT_2;
    let part = if is_far { part * 0.5 } else { part };
    let doublings = if is_far { doublings + 1.0 } else { doublings };
    let share = (part - 1.0) / (part + 1.0);
    let square = share * share;
    let series = 1.0
        + square
            * (0.333_333_34 + square * (0.2 + square * (0.142_857_15 + square * 0.111_111_11)));
    let answer = doublings * LN_2 + 2.0 * share * series;
    if value > 0.0 { answer } else { 0.0 }
}

/// Угол точки (`x`, `y`). У середины угла нет: ответ — ноль.
#[inline(always)]
pub(crate) fn atan2(y: f32, x: f32) -> f32 {
    let (across, up) = (x.abs(), y.abs());
    let is_steep = up > across;
    let (small, large) = if is_steep { (across, up) } else { (up, across) };
    let ratio = divide(small, large);
    let square = ratio * ratio;
    let angle = ratio
        * (0.999_977_26
            + square
                * (-0.332_623_47
                    + square
                        * (0.193_543_46
                            + square
                                * (-0.116_432_87
                                    + square * (0.052_653_32 + square * -0.011_721_2)))));
    let angle = if is_steep { FRAC_PI_2 - angle } else { angle };
    let angle = if x < 0.0 { PI - angle } else { angle };
    if y < 0.0 { -angle } else { angle }
}

/// Корень из отрицательного — ноль.
#[inline(always)]
pub(crate) fn sqrt(value: f32) -> f32 {
    // Корень, в отличие от синуса, стандарт задаёт до бита.
    if value > 0.0 { value.sqrt() } else { 0.0 }
}

/// Деление на ноль — ноль.
#[inline(always)]
pub(crate) fn divide(top: f32, bottom: f32) -> f32 {
    if bottom == 0.0 { 0.0 } else { top / bottom }
}

/// Случайное число от нуля до единицы, одно и то же для тех же `place` и `seed`. Считается целыми, поэтому
/// видеокарта даёт в точности такое же.
#[inline(always)]
pub(crate) fn rand(place: f32, seed: f32) -> f32 {
    // У нуля два вида записи, а ответ должен быть один.
    let bits = |value: f32| if value == 0.0 { 0 } else { value.to_bits() };
    let mut mixed = bits(place).wrapping_mul(0x9E37_79B1) ^ bits(seed).wrapping_mul(0x85EB_CA77);
    mixed ^= mixed >> 15;
    mixed = mixed.wrapping_mul(0x2C1B_3C6D);
    mixed ^= mixed >> 12;
    mixed = mixed.wrapping_mul(0x297A_2D39);
    mixed ^= mixed >> 15;
    f32::from_bits((mixed >> 9) | 0x3F80_0000) - 1.0
}

#[inline(always)]
pub(crate) fn less(one: f32, other: f32) -> f32 {
    if one < other { 1.0 } else { 0.0 }
}

#[inline(always)]
pub(crate) fn equal(one: f32, other: f32) -> f32 {
    if one == other { 1.0 } else { 0.0 }
}

#[inline(always)]
pub(crate) fn select(condition: f32, then: f32, other: f32) -> f32 {
    if condition != 0.0 { then } else { other }
}

/// Делает число обычным: так проходит всё, что приходит снаружи, и каждый ответ.
///
/// Бесконечность, «не число» и числа мельче `f32::MIN_POSITIVE` становятся нулём: мелкие видеокарта вправе
/// обнулить сама, а у процессора они бы остались. Ноль с минусом становится обычным нулём.
#[inline(always)]
pub(crate) fn finish(value: f32) -> f32 {
    const POWER: u32 = 0x7F80_0000;
    let power = value.to_bits() & POWER;
    if power == POWER || power == 0 {
        0.0
    } else {
        value
    }
}
