//! Сколько звук затихает, пройдя через несколько узлов подряд.
//!
//! Задержки складываются, а затухания — нет: зал после эха умолкает немногим позже того из них, что звенит дольше.
//! Сумма обещала бы лишние секунды прогрева, и вживую их пришлось бы ждать человеку.
use crate::node::Lasting;

/// Всё, что отделяет последний звук на входе от тишины на выходе.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Settling {
    /// То, что длится ровно столько, сколько сказано: задержки и хвосты с концом.
    steady: Lasting,
    /// За сколько отсчётов каждое затухание само по себе доходит до тишины. От долгих к коротким.
    decays: Vec<f64>,
}

/// Повторы эха идут шагами, а не сплошным спадом, и к концу звука от этого бывает чуть больше. Двойной запас (6 дБ) это
/// покрывает; он нужен, только когда затуханий несколько.
const MARGIN: f64 = 2.0;
/// На столько шагов делится самое долгое затухание. Ошибка шага только удлиняет ответ, здесь — на один процент.
const STEPS: f64 = 512.0;

impl Settling {
    pub(crate) const NONE: Self = Self {
        steady: Lasting::NONE,
        decays: Vec::new(),
    };

    pub(crate) const fn steady(length: Lasting) -> Self {
        Self {
            steady: length,
            decays: Vec::new(),
        }
    }

    /// Затухание, которое доходит до тишины за `frames` отсчётов.
    pub(crate) fn decay(frames: f64) -> Self {
        Self {
            steady: Lasting::NONE,
            decays: vec![frames],
        }
    }

    /// Звук проходит сначала через это, потом через `next`.
    #[must_use]
    pub(crate) fn then(mut self, next: Self) -> Self {
        self.steady = self.steady.plus(next.steady);
        self.decays.extend(next.decays);
        self.decays.sort_by(|one, other| other.total_cmp(one));
        self
    }

    /// Не короче ни одной из двух ветвей, что бы ни стояло за ними дальше.
    #[must_use]
    pub(crate) fn beside(self, other: Self) -> Self {
        let (long, short) = if self.decays.len() >= other.decays.len() {
            (self.decays, other.decays)
        } else {
            (other.decays, self.decays)
        };
        let paired = short
            .into_iter()
            .map(Some)
            .chain(std::iter::repeat(None::<f64>));
        let decays = long.into_iter().zip(paired);
        Self {
            steady: self.steady.max(other.steady),
            decays: decays
                .map(|(own, other)| other.map_or(own, |other| own.max(other)))
                .collect(),
        }
    }

    /// Через сколько звук станет тише `quiet`.
    pub(crate) fn lasting(&self, quiet: f32) -> Lasting {
        self.steady.plus(Lasting::Frames(
            self.fades_in(f64::from(quiet)).ceil() as u64
        ))
    }

    /// Затухания подряд — это цепочка сосудов: каждый отдаёт следующему долю того, что в нём есть. Звук кончился, когда
    /// во всех вместе осталось меньше `quiet`.
    fn fades_in(&self, quiet: f64) -> f64 {
        let longest = self.decays.first().copied().unwrap_or(0.0);
        let sum: f64 = self.decays.iter().sum();
        let depth = -quiet.ln();
        if self.decays.len() < 2 || longest <= 0.0 || depth <= 0.0 {
            return sum;
        }
        let step = longest / STEPS;
        let mut vessels = vec![0.0; self.decays.len()];
        vessels[0] = 1.0;
        let mut passed = 0.0;
        while passed < sum && vessels.iter().sum::<f64>() > quiet / MARGIN {
            let mut poured = 0.0;
            for (vessel, decay) in vessels.iter_mut().zip(&self.decays) {
                // Неявный шаг: спад выходит не быстрее настоящего.
                let share = depth * step / decay.max(step * depth);
                let left = (*vessel + poured) / (1.0 + share);
                poured = left * share;
                *vessel = left;
            }
            passed += step;
        }
        passed.min(sum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIET: f32 = 1e-4;

    fn frames(settling: &Settling) -> f64 {
        settling.lasting(QUIET).frames().unwrap() as f64
    }

    #[test]
    fn delays_add_up_and_decays_hardly_do() {
        let room = || Settling::decay(480_000.0);
        let echo = || Settling::decay(300_000.0);
        assert_eq!(frames(&room()), 480_000.0, "одно затухание — как сказано");
        let delay = Settling::steady(Lasting::Frames(1000));
        assert_eq!(frames(&room().then(delay)), 481_000.0);
        let both = frames(&echo().then(room()));
        assert!((500_000.0..620_000.0).contains(&both), "{both}");
        // Порядок ничего не меняет, одинаковые соседи — самый долгий случай, но и он короче суммы.
        assert_eq!(both, frames(&room().then(echo())));
        let twins = frames(&room().then(room()));
        assert!((600_000.0..900_000.0).contains(&twins), "{twins}");
        let endless = Settling::steady(Lasting::Endless);
        assert_eq!(
            room().then(endless).lasting(QUIET),
            Lasting::Endless,
            "что не кончается, не кончается и в цепочке"
        );
    }

    /// Ответ проверяется самим звуком: удар проходит через два затухания подряд, и после названного срока от него
    /// остаётся меньше тишины, а за треть до срока — ещё больше.
    #[test]
    fn a_real_pair_of_decays_is_silent_by_then_and_not_long_before() {
        for (first, second) in [(4000.0f64, 4000.0), (6000.0, 2500.0), (1200.0, 9000.0)] {
            let depth = -f64::from(QUIET).ln();
            let shares = [first, second].map(|decay| depth / decay);
            let promised = frames(&Settling::decay(first).then(Settling::decay(second)));
            let mut held = [1.0, 0.0];
            let left_after = |frames: f64| {
                held = [1.0, 0.0];
                for _ in 0..frames as usize {
                    let poured = held[0] * shares[0];
                    held[0] -= poured;
                    held[1] += poured - held[1] * shares[1];
                }
                held[0] + held[1]
            };
            let mut left_after = left_after;
            let quiet = f64::from(QUIET);
            assert!(left_after(promised) <= quiet, "{first} и {second}");
            assert!(left_after(promised * 0.67) > quiet, "{first} и {second}");
        }
    }

    #[test]
    fn a_branch_never_shortens_what_comes_after_it() {
        let long = Settling::decay(9000.0);
        let many = Settling::decay(3000.0)
            .then(Settling::decay(2000.0))
            .then(Settling::steady(Lasting::Frames(700)));
        let joined = long.clone().beside(many.clone());
        assert_eq!(joined, many.clone().beside(long.clone()));
        let after = || Settling::decay(5000.0);
        for branch in [long, many] {
            assert!(frames(&joined.clone().then(after())) >= frames(&branch.then(after())));
        }
    }
}
