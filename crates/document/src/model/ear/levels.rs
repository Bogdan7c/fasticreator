//! Насколько громко в файле в каждый момент и какую громкость считать полной.
//!
//! Тихая и громкая песни двигают клип одинаково: полная громкость — это сильный удар того куска
//! песни, который стоит в монтаже.
use super::Hears;
use crate::model::time::{Time, TimeSpan};

/// Тише этого звука нет, и растягивать шум до полного размаха незачем: это −60 дБ.
const SILENCE: f32 = 1e-3;
/// Громкость судят по самым громким мгновениям секунд. Одиночный хлопок не делает остальную песню
/// тихой, поэтому берётся не самая громкая секунда, а громче четырёх из пяти.
const LOUD_SHARE: f32 = 0.8;
/// Но и редкие удары в почти пустом файле не должны раздуться сильнее, чем втрое.
const LEAST_REFERENCE: f32 = 0.35;
/// С чем сравнивается удар: с тем, что звучало перед ним столько секунд.
const BEFORE_BEAT: f32 = 0.15;

#[derive(Debug, Clone)]
pub struct Levels {
    /// Размах звука через равные доли секунды.
    steps: Vec<f32>,
    per_second: f32,
}

essence::essence! {
    struct Levels { steps, per_second }
}

/// Одну и ту же песню слышат сотни клипов, а сверяют её после каждой правки: сама себе она равна без перебора.
impl PartialEq for Levels {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
            || self.per_second == other.per_second && self.steps == other.steps
    }
}

impl Levels {
    /// `power` — мощность звука, `per_second` раз в секунду.
    pub fn new(power: &[f32], per_second: u32, hears: Hears) -> Self {
        let per_second = per_second.max(1) as f32;
        let mut steps: Vec<f32> = power.iter().map(|power| power.max(0.0).sqrt()).collect();
        if hears == Hears::Beats {
            let before = (BEFORE_BEAT * per_second).round().max(1.0) as usize;
            steps = rises(&steps, before);
        }
        Self { steps, per_second }
    }

    /// Размах в момент файла `at`. За краями файла тихо.
    pub fn at(&self, at: Time) -> f32 {
        let step = at.as_secs_f64() * f64::from(self.per_second);
        if step < 0.0 {
            return 0.0;
        }
        let (index, share) = (step.floor() as usize, step.fract() as f32);
        let known = |index: usize| self.steps.get(index).copied().unwrap_or(0.0);
        known(index) + (known(index + 1) - known(index)) * share
    }

    /// Размах, который считать полным, если из файла звучат только эти отрезки. `None` — в них
    /// тишина.
    pub fn full_within(&self, parts: &[TimeSpan]) -> Option<f32> {
        let index = |at: Time| {
            let step = at.as_secs_f64() * f64::from(self.per_second);
            (step.max(0.0) as usize).min(self.steps.len())
        };
        let second = (self.per_second as usize).max(1);
        let highest = |part: &[f32]| part.iter().copied().fold(0.0, f32::max);
        let mut seconds: Vec<f32> = parts
            .iter()
            .flat_map(|part| {
                let (from, to) = (index(part.start()), index(part.end()));
                self.steps[from..to.max(from)].chunks(second).map(highest)
            })
            .collect();
        seconds.sort_by(f32::total_cmp);
        let loudest = *seconds.last()?;
        let place = ((seconds.len() - 1) as f32 * LOUD_SHARE).round() as usize;
        (loudest > SILENCE).then(|| seconds[place].max(loudest * LEAST_REFERENCE))
    }
}

/// Насколько каждый замер громче того, что звучало перед ним: ровный звук даёт ноль.
fn rises(steps: &[f32], before: usize) -> Vec<f32> {
    let mut sum = 0.0_f64;
    let rises = steps.iter().enumerate().map(|(index, step)| {
        let mean = (sum / before as f64) as f32;
        sum += f64::from(*step);
        if let Some(gone) = index.checked_sub(before) {
            sum -= f64::from(steps[gone]);
        }
        (step - mean).max(0.0)
    });
    rises.collect()
}
