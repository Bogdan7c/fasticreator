//! С какой скоростью видеокарта проходит этот граф. По ней прогрев режется на куски, которые не держат соседей, и по ней
//! же видно, успеет ли он вообще.
use std::{cell::Cell, time::Duration};

/// Скорость, какой её знают сейчас.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Known {
    /// Отсчётов в секунду. `None` — ещё ничего не известно.
    frames_a_second: Option<f64>,
    /// Её измерили, а не нащупали.
    is_measured: bool,
    /// Сколько кусков дождались за всё время.
    measures: u32,
    /// Сколько кусков с тех пор вернулось раньше, чем за ними пришли.
    returned: u32,
    /// Сколько раз с тех пор кусок застали в пути.
    caught: u32,
}

/// Живёт столько же, сколько память графа: после прыжка мерить заново незачем.
#[derive(Debug, Default)]
pub(super) struct CardSpeed(Cell<Known>);

/// Насколько верить замеру, который хуже прежнего: его могла задержать чужая работа, но могла и сама карта занять себя
/// надолго.
const TRUST_IN_WORSE: f64 = 0.3;
/// Столько замеров нужно, чтобы судить о скорости.
const ENOUGH_MEASURES: u32 = 3;
/// Во сколько раз растёт кусок, пока скорость нащупывают.
const GROWTH: f64 = 2.0;
/// Через столько кусков, вернувшихся загодя, пробуют кусок крупнее: видеокарта могла и ускориться.
const PATIENT_FOR: u32 = 16;

impl CardSpeed {
    /// Кусок в `frames` отсчётов дождались: считался он `spent`.
    pub(super) fn learn(&self, frames: u32, spent: Duration) {
        let fresh = f64::from(frames) / spent.as_secs_f64().max(1e-6);
        let known = self.0.get();
        let speed = match known.frames_a_second {
            Some(speed) if known.is_measured && fresh < speed => {
                speed + (fresh - speed) * TRUST_IN_WORSE
            }
            _ => fresh,
        };
        self.0.set(Known {
            frames_a_second: Some(speed),
            is_measured: true,
            measures: known.measures.saturating_add(1),
            returned: 0,
            caught: 0,
        });
    }

    /// Можно ли по ней загадывать надолго. Первые куски идут медленнее: карта просыпается и чистит память графа.
    pub(super) fn is_settled(&self) -> bool {
        self.0.get().measures >= ENOUGH_MEASURES
    }

    /// Кусок застали в пути. Отвечает, стоит ли дождаться его, чтобы узнать скорость: каждый раз ждать некогда.
    pub(super) fn wants_measure(&self) -> bool {
        let mut known = self.0.get();
        known.caught += 1;
        self.0.set(known);
        !known.is_measured || known.caught >= PATIENT_FOR
    }

    /// Кусок вернулся раньше, чем за ним пришли: не дольше, чем через `within`, а точнее неизвестно. Следующий вправе быть
    /// крупнее, чем помещается в `slice`. Вырастет лишнего — его застанут в пути и тогда измерят точно.
    pub(super) fn returned_early(&self, frames: u32, within: Duration, slice: Duration) {
        let mut known = self.0.get();
        known.returned += 1;
        if !known.is_measured || known.returned >= PATIENT_FOR {
            let at_least = f64::from(frames) / within.as_secs_f64().max(1e-6);
            let bolder = f64::from(frames) * GROWTH / slice.as_secs_f64().max(1e-6);
            let bolder = bolder.max(at_least);
            let least = known.frames_a_second.unwrap_or(0.0);
            known.frames_a_second = Some(bolder.max(least));
            known.is_measured &= bolder <= least;
            known.returned = 0;
        }
        self.0.set(known);
    }

    /// Сколько отсчётов видеокарта пройдёт за `time`.
    pub(super) fn frames_in(&self, time: Duration) -> Option<u32> {
        let speed = self.0.get().frames_a_second?;
        // Число больше допустимого упирается в предел: столько за раз всё равно не отправить.
        Some((speed * time.as_secs_f64()) as u32)
    }

    /// За сколько она пройдёт `frames` отсчётов.
    pub(super) fn time_for(&self, frames: i64) -> Option<Duration> {
        let speed = self.0.get().frames_a_second?;
        let seconds = frames.max(0) as f64 / speed;
        Some(Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLICE: Duration = Duration::from_millis(4);

    #[test]
    fn a_better_piece_is_believed_at_once_and_a_worse_one_little_by_little() {
        let speed = CardSpeed::default();
        assert_eq!(speed.frames_in(Duration::from_secs(1)), None);
        speed.learn(480, Duration::from_millis(10));
        assert_eq!(speed.frames_in(Duration::from_millis(20)), Some(960));
        speed.learn(960, Duration::from_millis(10));
        assert_eq!(speed.time_for(96_000), Some(Duration::from_secs(1)));
        speed.learn(96, Duration::from_millis(10));
        let known = speed.frames_in(Duration::from_secs(1)).unwrap();
        assert!((60_000..80_000).contains(&known), "{known}");
        for _ in 0..40 {
            speed.learn(96, Duration::from_millis(10));
        }
        assert!(speed.frames_in(Duration::from_secs(1)).unwrap() < 9_700);
        assert_eq!(speed.time_for(-5), Some(Duration::ZERO));
    }

    /// Кусок растёт, пока его не застанут в пути. Замер сразу ставит всё на место, а дальше размер держится.
    #[test]
    fn a_piece_grows_until_it_is_caught_on_its_way() {
        let speed = CardSpeed::default();
        let mut frames = 512;
        for _ in 0..3 {
            speed.returned_early(frames, SLICE * 3, SLICE);
            let next = speed.frames_in(SLICE).unwrap();
            assert_eq!(next, frames * 2);
            frames = next;
        }
        speed.learn(frames, SLICE * 2);
        assert_eq!(speed.frames_in(SLICE), Some(frames / 2));
        for _ in 1..PATIENT_FOR {
            speed.returned_early(frames / 2, SLICE * 3, SLICE);
            assert_eq!(speed.frames_in(SLICE), Some(frames / 2));
        }
        speed.returned_early(frames / 2, SLICE * 3, SLICE);
        assert_eq!(speed.frames_in(SLICE), Some(frames), "проба крупнее");
        assert!(
            speed.wants_measure(),
            "нащупанное проверяют при первом случае"
        );
        speed.learn(frames, SLICE);
        let asked = (1..PATIENT_FOR).filter(|_| speed.wants_measure());
        assert_eq!(asked.count(), 0, "а измеренное — изредка");
        assert!(speed.wants_measure());
    }
}
