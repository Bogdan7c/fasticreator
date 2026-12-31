//! Ряд измерений: середина, хвосты и худшее. Среднего нет нарочно: заминка в нём прячется.
use crate::rows::number;
use std::time::Duration;

pub fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

/// Значение, которого не превышают в `percent` случаях из ста. Ряд уже по порядку; пустому сказать нечего.
pub fn share(sorted: &[f64], percent: usize) -> Option<f64> {
    let last = sorted.len().checked_sub(1)?;
    sorted.get(last * percent / 100).copied()
}

/// Ряд времён в миллисекундах.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spread([f64; 4]);

impl Spread {
    const NAMES: [&str; 4] = ["p50", "p95", "p99", "worst"];

    /// `None` — ряд пуст.
    pub fn of(times: impl IntoIterator<Item = Duration>) -> Option<Self> {
        let mut times: Vec<f64> = times.into_iter().map(milliseconds).collect();
        times.sort_unstable_by(f64::total_cmp);
        let at = |percent| share(&times, percent);
        Some(Self([at(50)?, at(95)?, at(99)?, at(100)?]))
    }

    pub const fn ninety_nine(&self) -> f64 {
        self.0[2]
    }

    pub const fn worst(&self) -> f64 {
        self.0[3]
    }

    pub fn numbers(&self) -> impl Iterator<Item = (&'static str, f64)> {
        Self::NAMES.into_iter().zip(self.0)
    }

    pub fn told(&self) -> String {
        let [half, most, nearly_all, worst] = self.0.map(number);
        format!("p50 {half}, p95 {most}, p99 {nearly_all}, худшее {worst} мс")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tails_are_told_apart_from_the_middle() {
        let times = (1..=1_000).rev().map(Duration::from_millis);
        let spread = Spread::of(times).unwrap();
        let numbers: Vec<_> = spread.numbers().collect();
        assert_eq!(
            numbers,
            [
                ("p50", 500.0),
                ("p95", 950.0),
                ("p99", 990.0),
                ("worst", 1_000.0)
            ]
        );
        assert_eq!(Spread::of([]), None);
    }
}
