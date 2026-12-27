//! Общая математика эталона и шейдера: фаза, синус и шум.
//!
//! Одна и та же формула записана дважды, на Rust и на WGSL, и обе записи лежат рядом. Встроенный синус
//! видеокарты точен только до 1/2048 — это слышно, поэтому здесь свой, из сложений и умножений.

/// Доля оборота, где `2^32` — целый оборот. Лишние обороты пропадают сами, без потери точности.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Phase(pub u32);

/// Долей в обороте.
const TURN: f64 = 4_294_967_296.0;

impl Phase {
    /// Дробная часть оборотов.
    pub(crate) fn of_turns(turns: f64) -> Self {
        // Приведение отбрасывает дробь доли: она меньше шага и ни на что не влияет.
        Self((turns.rem_euclid(1.0) * TURN) as u32)
    }

    /// Ближайший шаг фазы за один отсчёт.
    pub(crate) fn step(turns_per_frame: f64) -> Self {
        Self((turns_per_frame.rem_euclid(1.0) * TURN).round() as u64 as u32)
    }

    /// Фаза через `frames` отсчётов: `ramp` — на сколько за каждый отсчёт растёт сам шаг.
    pub(crate) fn after(self, frames: u32, step: Self, ramp: f32) -> Self {
        let steady = self.0.wrapping_add(step.0.wrapping_mul(frames));
        if ramp == 0.0 {
            return Self(steady);
        }
        let extra = ramp * (frames as f32) * (frames as f32 - 1.0) * 0.5;
        Self(steady.wrapping_add(((extra - extra.floor()) * TURN as f32) as u32))
    }
}

/// Синус фазы.
pub fn sine(phase: Phase) -> f32 {
    let turns = phase.0.cast_signed() as f32 * (1.0 / TURN as f32);
    let near = if turns.abs() > 0.25 {
        0.5f32.copysign(turns) - turns
    } else {
        turns
    };
    let angle = near * std::f32::consts::TAU;
    let square = angle * angle;
    let mut sum = SINE[0];
    for part in &SINE[1..] {
        sum = sum * square + part;
    }
    angle + angle * square * sum
}

/// Ряд Тейлора без первого члена, старшие впереди. На четверти оборота ошибка меньше 6e-8.
const SINE: [f32; 5] = [
    -2.505_210_8e-8,
    2.755_731_9e-6,
    -1.984_127e-4,
    8.333_333e-3,
    -1.666_666_7e-1,
];

/// Затухание: `e` в степени `-x`. Меньше нуля `x` не бывает.
///
/// Встроенная экспонента видеокарты вольна ошибиться на десятки последних разрядов, а здесь из неё складывают фазу
/// звука, у которого падает высота.
pub fn fall(x: f32) -> f32 {
    if x >= SILENT_AFTER {
        return 0.0;
    }
    let x = x.max(0.0);
    let halvings = (x * std::f32::consts::LOG2_E + 0.5).floor();
    // Логарифм двух разбит на части, чтобы разность не потеряла разрядов.
    let rest = (x - halvings * 0.693_359_4) + halvings * 2.121_944_4e-4;
    let mut sum = FALL[0];
    for part in &FALL[1..] {
        sum = sum * rest + part;
    }
    sum * f32::from_bits((127 - halvings as u32) << 23)
}

/// Дальше ответ меньше самого маленького обычного числа.
const SILENT_AFTER: f32 = 87.0;

/// Ряд Тейлора экспоненты, старшие члены впереди.
const FALL: [f32; 8] = [
    -1.984_127e-4,
    1.388_888_9e-3,
    -8.333_333e-3,
    4.166_666_7e-2,
    -1.666_666_7e-1,
    0.5,
    -1.0,
    1.0,
];

/// Предсказуемый шум от −1 до 1: одному номеру всегда отвечает одно число.
pub fn noise(seed: u32, number: u32) -> f32 {
    let mut mixed = seed.wrapping_mul(0x9e37_79b9) ^ number;
    mixed = (mixed ^ (mixed >> 16)).wrapping_mul(0x7feb_352d);
    mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x846c_a68b);
    mixed ^= mixed >> 16;
    // Двадцать четыре бита помещаются в `f32` без округления.
    (mixed >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
}

/// То же самое для шейдера.
pub(crate) const WGSL: &str = "
fn host_sine(phase: u32) -> f32 {
    let turns = f32(bitcast<i32>(phase)) * (1.0 / 4294967296.0);
    let near = select(turns, select(-0.5, 0.5, turns > 0.0) - turns, abs(turns) > 0.25);
    let angle = near * 6.2831855;
    let square = angle * angle;
    var sum = -2.5052108e-8;
    sum = sum * square + 2.7557319e-6;
    sum = sum * square - 1.984127e-4;
    sum = sum * square + 8.333333e-3;
    sum = sum * square - 1.6666667e-1;
    return angle + angle * square * sum;
}
fn host_fall(x: f32) -> f32 {
    if x >= 87.0 { return 0.0; }
    let passed = max(x, 0.0);
    let halvings = floor(passed * 1.442695 + 0.5);
    let rest = (passed - halvings * 0.6933594) + halvings * 2.1219444e-4;
    var sum = -1.984127e-4;
    sum = sum * rest + 1.3888889e-3;
    sum = sum * rest - 8.333333e-3;
    sum = sum * rest + 4.1666667e-2;
    sum = sum * rest - 1.6666667e-1;
    sum = sum * rest + 0.5;
    sum = sum * rest - 1.0;
    sum = sum * rest + 1.0;
    return sum * bitcast<f32>((127u - u32(halvings)) << 23u);
}
fn host_noise(seed: u32, number: u32) -> f32 {
    var mixed = (seed * 0x9e3779b9u) ^ number;
    mixed = (mixed ^ (mixed >> 16u)) * 0x7feb352du;
    mixed = (mixed ^ (mixed >> 15u)) * 0x846ca68bu;
    mixed = mixed ^ (mixed >> 16u);
    return f32(mixed >> 8u) * (2.0 / 16777216.0) - 1.0;
}
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sine_is_exact_to_the_last_digits() {
        let mut worst = 0.0f64;
        for index in 0..100_000u32 {
            let phase = Phase(index.wrapping_mul(42_949));
            let exact = (f64::from(phase.0) / TURN * std::f64::consts::TAU).sin();
            worst = worst.max((f64::from(sine(phase)) - exact).abs());
        }
        assert!(worst < 3e-7, "{worst:e}");
        assert_eq!(sine(Phase(0)), 0.0);
        // Четверть и три четверти оборота — вершины волны.
        assert!((sine(Phase(1 << 30)) - 1.0).abs() < 3e-7);
        assert!((sine(Phase(3 << 30)) + 1.0).abs() < 3e-7);
    }

    #[test]
    fn the_fall_is_exact_to_the_last_digits_and_ends_in_silence() {
        let steps = (0..90_000).map(|step| step as f32 * 1e-3);
        for x in steps {
            let exact = (-f64::from(x)).exp();
            let apart = (f64::from(fall(x)) - exact).abs();
            assert!(apart <= 3e-7 * exact + 2e-38, "{x}: {apart:e}");
        }
        assert_eq!((fall(0.0), fall(-3.0), fall(1e9)), (1.0, 1.0, 0.0));
        assert_eq!(fall(f32::INFINITY), 0.0);
    }

    /// Через час звучания фаза та же, что посчитана напрямую: она не копится.
    #[test]
    fn a_step_of_phase_keeps_its_place() {
        let per_frame = 440.0 / 48_000.0;
        let hour = 48_000.0 * 3600.0;
        let base = Phase::of_turns(per_frame * hour);
        let ahead = base.after(1000, Phase::step(per_frame), 0.0);
        let exact = Phase::of_turns(per_frame * (hour + 1000.0));
        let apart = ahead.0.wrapping_sub(exact.0).cast_signed();
        assert!(apart.abs() < 2000, "{apart}");
    }

    #[test]
    fn noise_is_repeatable_and_balanced() {
        let sum: f64 = (0..100_000).map(|n| f64::from(noise(5, n))).sum();
        assert!((sum / 100_000.0).abs() < 0.01, "{sum}");
        assert_eq!(noise(5, 77), noise(5, 77));
        assert_ne!(noise(5, 77), noise(6, 77));
    }
}
