//! Расходятся ли двое часов. Из пар «который час на одних — сколько прошло на других» выходят наклон, его погрешность и самое большое
//! отклонение от прямой.

/// Одно наблюдение: время по первым часам и показание вторых, в секундах.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    pub at: f64,
    pub shows: f64,
}

/// Прямая, на которую лучше всего ложатся наблюдения.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drift {
    /// На сколько вторые часы уходят за секунду первых. У часов, которые идут вровень и показывают время, это единица.
    pub slope: f64,
    /// Обычная ошибка наклона: наблюдения дрожат, и на коротком прогоне наклон знают плохо.
    pub uncertainty: f64,
    /// Самое большое отклонение от прямой, в секундах.
    pub farthest: f64,
}

/// `None` — наблюдений мало или они сделаны в один миг.
pub fn drift_of(beats: &[Beat]) -> Option<Drift> {
    let count = beats.len() as f64;
    if beats.len() < 3 {
        return None;
    }
    let middle = |of: fn(&Beat) -> f64| beats.iter().map(of).sum::<f64>() / count;
    let (at, shows) = (middle(|beat| beat.at), middle(|beat| beat.shows));
    let spread: f64 = beats.iter().map(|beat| (beat.at - at).powi(2)).sum();
    if spread <= 0.0 {
        return None;
    }
    let together = beats
        .iter()
        .map(|beat| (beat.at - at) * (beat.shows - shows));
    let slope = together.sum::<f64>() / spread;
    let misses = beats
        .iter()
        .map(|beat| beat.shows - shows - slope * (beat.at - at));
    let (squares, farthest) = misses.fold((0.0, 0.0f64), |(squares, farthest), miss| {
        (squares + miss * miss, farthest.max(miss.abs()))
    });
    Some(Drift {
        slope,
        uncertainty: (squares / (count - 2.0) / spread).sqrt(),
        farthest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Часы спешат на `haste` долей и дрожат на пять миллисекунд, как вызовы карты.
    fn beats(length: f64, haste: f64) -> Vec<Beat> {
        let times = (0..(length * 200.0) as usize).map(|step| step as f64 / 200.0);
        times
            .map(|at| {
                // Дрожь повторяется, но не в такт секундам.
                let shiver = (at * 137.0).fract() * 0.005;
                Beat {
                    at,
                    shows: at * (1.0 + haste) - shiver,
                }
            })
            .collect()
    }

    #[test]
    fn haste_is_found_under_the_shiver() {
        for haste in [0.0, 1e-3, -1e-3] {
            let found = drift_of(&beats(20.0, haste)).unwrap();
            let miss = (found.slope - 1.0 - haste).abs();
            assert!(miss < 5.0 * found.uncertainty, "{haste}: {found:?}");
            assert!(found.uncertainty < 1e-4, "{found:?}");
            assert!((0.002..0.006).contains(&found.farthest), "{found:?}");
        }
    }

    /// Чем короче прогон, тем хуже известен наклон, и это сказано числом.
    #[test]
    fn a_short_run_knows_that_it_knows_little() {
        let [short, long] = [1.0, 30.0].map(|length| drift_of(&beats(length, 0.0)).unwrap());
        assert!(short.uncertainty > 50.0 * long.uncertainty);
    }

    #[test]
    fn nothing_is_said_about_nothing() {
        assert_eq!(drift_of(&[]), None);
        let still = Beat {
            at: 1.0,
            shows: 2.0,
        };
        assert_eq!(drift_of(&[still; 5]), None);
    }
}
