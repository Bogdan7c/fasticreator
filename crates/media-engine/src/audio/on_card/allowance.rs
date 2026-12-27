//! Сколько времени поток звука ещё вправе потратить на графы.
//!
//! Срока у отдельного блока мало: если опаздывает каждый, каждый забирает свой срок целиком, и звук готовится
//! медленнее, чем играет. Мало и запаса у отдельного графа: вместе они снова заняли бы больше времени, чем есть.
//! Поэтому запас один на всё сведение. Тратят его ожидание видеокарты и счёт эталона, а возвращает только сыгранный
//! звук, и то не весь: остальное время нужно самому сведению.
//!
//! Чем важнее дело, тем глубже ему разрешено залезть в запас. Ждать видеокарту можно, пока цела доля эталона. Эталон
//! догоняет, пока запас есть. А тот, что уже ведёт звук, доведёт его и немного в долг: обрыв слышнее всего.
use super::settings::LivePace;
use std::{cell::Cell, rc::Rc, time::Duration};

/// Слышит ли уже человек этот звук.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::audio) enum Stage {
    /// Проигрыватель только запускается: первый кусок ещё не сведён.
    Starting,
    Playing,
}

/// На что нужно время.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Need {
    /// Подождать видеокарту.
    Wait,
    /// Довести эталон до места, где видеокарта опоздала.
    CatchUp,
    /// Посчитать эталоном следующий блок, когда звук уже ведёт он.
    KeepGoing,
}

#[derive(Clone, Copy, Debug)]
struct Account {
    stage: Stage,
    /// Сколько секунд ушло до первого звука.
    starting: f64,
    /// Сколько секунд звука надо сыграть, чтобы расплатиться за потраченное.
    owed: f64,
    /// Сколько секунд монтажа звучит за секунду.
    speed: f64,
}

/// Общий запас времени. Копии смотрят на один и тот же.
#[derive(Clone, Debug)]
pub(in crate::audio) struct Allowance(Rc<Cell<Account>>);

impl Default for Allowance {
    fn default() -> Self {
        Self(Rc::new(Cell::new(Account {
            stage: Stage::Starting,
            starting: 0.0,
            owed: 0.0,
            speed: 1.0,
        })))
    }
}

impl Allowance {
    /// Проигрыватель пускается заново на скорости `speed`: запас снова полон, и пока ничего не звучит, ждать можно
    /// дольше.
    pub(in crate::audio) fn start(&self, speed: f64) {
        let is_sane = speed.is_finite() && speed > 0.0;
        self.0.set(Account {
            stage: Stage::Starting,
            starting: 0.0,
            owed: 0.0,
            speed: if is_sane { speed } else { 1.0 },
        });
    }

    pub(super) fn stage(&self) -> Stage {
        self.0.get().stage
    }

    /// Сколько ещё можно потратить на `need`.
    pub(super) fn left(&self, pace: &LivePace, need: Need) -> Duration {
        let account = self.0.get();
        let left = match account.stage {
            Stage::Starting => pace.start_patience.as_secs_f64() - account.starting,
            Stage::Playing => {
                let spent = account.owed * share(pace);
                let floor = match need {
                    Need::Wait => pace.catch_up_patience.as_secs_f64(),
                    Need::CatchUp => 0.0,
                    Need::KeepGoing => -pace.patience.as_secs_f64(),
                };
                whole(pace) - spent - floor
            }
        };
        Duration::from_secs_f64(left.max(0.0))
    }

    pub(super) fn spend(&self, pace: &LivePace, time: Duration) {
        let mut account = self.0.get();
        let time = time.as_secs_f64();
        match account.stage {
            Stage::Starting => account.starting += time,
            Stage::Playing => {
                // Глубже долг не растёт: заминку системы звук не отрабатывает.
                let deepest = whole(pace) + pace.patience.as_secs_f64();
                account.owed = (account.owed + time / share(pace)).min(deepest / share(pace));
            }
        }
        self.0.set(account);
    }

    /// Сведено ещё столько звука, который услышат.
    pub(in crate::audio) fn earn(&self, sounded: Duration) {
        if sounded.is_zero() {
            return;
        }
        let mut account = self.0.get();
        account.stage = Stage::Playing;
        account.owed = (account.owed - sounded.as_secs_f64() / account.speed).max(0.0);
        self.0.set(account);
    }
}

fn whole(pace: &LivePace) -> f64 {
    (pace.patience + pace.catch_up_patience).as_secs_f64()
}

fn share(pace: &LivePace) -> f64 {
    f64::from(pace.waiting_share)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn milliseconds(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    fn pace() -> LivePace {
        LivePace {
            patience: milliseconds(40),
            catch_up_patience: milliseconds(100),
            waiting_share: 0.5,
            start_patience: milliseconds(500),
            ..crate::audio::GraphSettings::default().live
        }
    }

    /// Сколько осталось на каждое дело, в миллисекундах.
    fn left(allowance: &Allowance) -> [u128; 3] {
        let needs = [Need::Wait, Need::CatchUp, Need::KeepGoing];
        needs.map(|need| {
            let left = allowance.left(&pace(), need) + Duration::from_nanos(500);
            left.as_millis()
        })
    }

    #[test]
    fn every_copy_spends_the_same_stock_and_waiting_leaves_the_reference_its_part() {
        let (one, pace) = (Allowance::default(), pace());
        let other = one.clone();
        assert_eq!(left(&one), [500; 3], "до пуска");
        other.spend(&pace, milliseconds(450));
        assert_eq!(left(&one), [50; 3]);
        one.earn(milliseconds(10));
        assert_eq!(left(&other), [40, 140, 180], "после первого звука");
        one.spend(&pace, milliseconds(30));
        other.spend(&pace, milliseconds(30));
        assert_eq!(left(&one), [0, 80, 120]);
        // Половина сыгранного возвращается, и сначала — эталону.
        other.earn(milliseconds(60));
        assert_eq!(left(&one), [10, 110, 150]);
        one.spend(&pace, milliseconds(5000));
        assert_eq!(left(&one), [0; 3]);
        one.earn(milliseconds(100));
        assert_eq!(left(&one), [0, 10, 50]);
        one.earn(milliseconds(5000));
        assert_eq!(left(&one), [40, 140, 180], "полнее полного не бывает");
    }

    /// Вдвое быстрее за секунду уходит две секунды монтажа, а времени на них столько же.
    #[test]
    fn a_fast_playback_earns_by_the_clock_and_not_by_the_montage() {
        let (allowance, pace) = (Allowance::default(), pace());
        allowance.start(2.0);
        allowance.earn(milliseconds(1));
        allowance.spend(&pace, milliseconds(140));
        allowance.earn(milliseconds(200));
        assert_eq!(left(&allowance), [0, 50, 90]);
    }
}
