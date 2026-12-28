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
    /// Сколько кусок стоит в очереди за чужой работой. Скорость графа тут ни при чём, и мельчить кусок бесполезно.
    queued: Duration,
    /// Прошлый кусок: сколько в нём было отсчётов и сколько он пробыл в пути.
    last: Option<(u32, Duration)>,
}

impl Known {
    /// Два куска разной длины показывают, что из времени в пути — счёт, а что — очередь: счёт растёт вместе с длиной.
    fn compare(&mut self, frames: u32, spent: Duration) {
        /// Куски почти одной длины ничего не говорят.
        const DIFFERENT: f64 = 1.25;
        self.queued = self.queued.min(spent);
        let Some((other, other_spent)) = self.last.replace((frames, spent)) else {
            return;
        };
        let (frames, other) = (f64::from(frames), f64::from(other));
        if frames.max(other) < frames.min(other) * DIFFERENT {
            return;
        }
        let (spent, other_spent) = (spent.as_secs_f64(), other_spent.as_secs_f64());
        let of_a_frame = ((spent - other_spent) / (frames - other)).max(0.0);
        let queued = (spent - of_a_frame * frames).max(0.0);
        if queued > self.queued.as_secs_f64() * DIFFERENT {
            // Очередь длиннее, чем думали: по прежним кускам граф казался медленнее, чем он есть. Скорость нащупают заново.
            self.is_measured = false;
        } else if of_a_frame > 0.0 {
            // Очередь рассосалась, и время ушло на счёт: граф медленнее, чем казалось.
            let speed = self.frames_a_second.unwrap_or(f64::INFINITY);
            self.frames_a_second = Some(speed.min(1.0 / of_a_frame));
            self.is_measured = true;
        }
        self.queued = Duration::from_secs_f64(queued);
    }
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

/// Во сколько раз карта должна быть быстрее звука, чтобы погоня имела смысл. Кажется медленнее — скорее всего, кусок ждал в
/// очереди за чужой работой, и мельчить его бесполезно: ждать он будет столько же, а звук уйдёт дальше.
const WORTH_CHASING: f64 = 4.0;

impl CardSpeed {
    /// Кусок в `frames` отсчётов дождались: считался он `spent`.
    pub(super) fn learn(&self, frames: u32, spent: Duration) {
        let fresh = f64::from(frames) / spent.as_secs_f64().max(1e-6);
        let mut known = self.0.get();
        known.compare(frames, spent);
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
            ..known
        });
    }

    /// Можно ли по ней загадывать надолго. Первые куски идут медленнее: карта просыпается и чистит память графа.
    pub(super) fn is_settled(&self) -> bool {
        self.0.get().measures >= ENOUGH_MEASURES
    }

    /// Кусок застали в пути: он там уже `elapsed`, а отведено ему `slice`. Быстрее карта не окажется, и следующий кусок будет
    /// мельче. Ждать его ради точного замера незачем: поток звука занят другим.
    pub(super) fn still_on_its_way(&self, frames: u32, elapsed: Duration, slice: Duration) {
        let known = self.0.get();
        let counted = elapsed.saturating_sub(known.queued);
        let at_most = f64::from(frames) / counted.as_secs_f64().max(1e-6);
        let is_slower = match known.frames_a_second {
            Some(speed) => at_most < speed,
            None => counted >= slice,
        };
        if is_slower {
            self.0.set(Known {
                frames_a_second: Some(at_most),
                is_measured: true,
                returned: 0,
                ..known
            });
        }
    }

    /// Кусок вернулся раньше, чем за ним пришли: через `seen` его ещё застали в пути, а через `within` уже нет. Следующий вправе
    /// быть крупнее, чем помещается в `slice`. Вырастет лишнего — его застанут в пути, и он снова станет мельче.
    pub(super) fn returned_early(
        &self,
        frames: u32,
        (seen, within): (Duration, Duration),
        slice: Duration,
    ) {
        let mut known = self.0.get();
        // Когда он вернулся на самом деле, неизвестно. На очередь списывают только то, что видели сами.
        known.compare(frames, seen);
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

    /// Та же скорость, но для кусков прогрева: не меньше [`WORTH_CHASING`] скоростей самого звука, у которого `rate` отсчётов в
    /// секунду.
    pub(super) fn for_slices(&self, rate: u32) -> Self {
        let mut known = self.0.get();
        let least = WORTH_CHASING * f64::from(rate);
        known.frames_a_second = known.frames_a_second.map(|speed| speed.max(least));
        Self(Cell::new(known))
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
    /// За куском пришли не скоро, и он давно вернулся.
    const NEVER_SEEN: (Duration, Duration) = (Duration::ZERO, Duration::from_millis(12));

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

    /// Кусок растёт, пока не задержится в пути. Тогда он сразу становится мельче, а дальше размер держится.
    #[test]
    fn a_piece_grows_until_it_is_caught_on_its_way() {
        let speed = CardSpeed::default();
        let mut frames = 512;
        for _ in 0..3 {
            speed.returned_early(frames, NEVER_SEEN, SLICE);
            let next = speed.frames_in(SLICE).unwrap();
            assert_eq!(next, frames * 2);
            frames = next;
        }
        speed.still_on_its_way(frames, SLICE / 100, SLICE);
        assert_eq!(speed.frames_in(SLICE), Some(frames), "ещё только уехал");
        speed.still_on_its_way(frames, SLICE * 2, SLICE);
        assert_eq!(speed.frames_in(SLICE), Some(frames / 2));
        for _ in 1..PATIENT_FOR {
            speed.returned_early(frames / 2, NEVER_SEEN, SLICE);
            assert_eq!(speed.frames_in(SLICE), Some(frames / 2));
        }
        speed.returned_early(frames / 2, NEVER_SEEN, SLICE);
        assert_eq!(speed.frames_in(SLICE), Some(frames), "проба крупнее");
        speed.returned_early(frames, NEVER_SEEN, SLICE);
        assert_eq!(speed.frames_in(SLICE), Some(frames * 2), "карта ускорилась");
    }

    /// Перед каждым куском в очереди стоит чужая работа, и он кажется медленным, каким бы коротким ни был. Мельче, чем нужно,
    /// чтобы догонять, он от этого не становится.
    #[test]
    fn waiting_in_a_queue_does_not_make_pieces_uselessly_small() {
        let speed = CardSpeed::default();
        for _ in 0..10 {
            speed.still_on_its_way(64, SLICE * 2, SLICE);
        }
        assert_eq!(speed.frames_in(SLICE), Some(32));
        let slices = speed.for_slices(48_000);
        assert_eq!(slices.frames_in(SLICE), Some(768));
        assert_eq!(slices.time_for(768), Some(SLICE));
    }

    /// Очередь держит каждый кусок по десять миллисекунд, а сам граф считается быстро. Куски это понимают и растут, пока счёт
    /// не займёт своё.
    #[test]
    fn the_queue_is_told_from_the_counting() {
        const QUEUE: Duration = Duration::from_millis(10);
        const COUNTED_A_SECOND: f64 = 2_000_000.0;
        let speed = CardSpeed::default();
        let mut frames = 512;
        for _ in 0..40 {
            let spent = QUEUE + Duration::from_secs_f64(f64::from(frames) / COUNTED_A_SECOND);
            for poll in 1..=5 {
                speed.still_on_its_way(frames, spent * poll / 6, SLICE);
            }
            speed.returned_early(frames, (spent * 5 / 6, spent), SLICE);
            frames = speed.for_slices(48_000).frames_in(SLICE).unwrap();
        }
        let most = COUNTED_A_SECOND * SLICE.as_secs_f64();
        let share = f64::from(frames) / most;
        assert!((0.4..2.1).contains(&share), "{frames} из {most}");
        // Очередь рассосалась: лишнего куски себе не позволяют.
        for _ in 0..40 {
            let spent = Duration::from_secs_f64(f64::from(frames) / COUNTED_A_SECOND);
            speed.still_on_its_way(frames, spent * 5 / 6, SLICE);
            speed.returned_early(frames, (spent * 5 / 6, spent), SLICE);
            frames = speed.for_slices(48_000).frames_in(SLICE).unwrap();
            assert!(f64::from(frames) < most * 2.5, "{frames} из {most}");
        }
    }

    /// Первый кусок застрял: о скорости узнают, не дожидаясь его.
    #[test]
    fn a_stuck_first_piece_tells_the_speed_too() {
        let speed = CardSpeed::default();
        speed.still_on_its_way(512, SLICE / 2, SLICE);
        assert_eq!(speed.frames_in(SLICE), None);
        speed.still_on_its_way(512, SLICE * 8, SLICE);
        assert_eq!(speed.frames_in(SLICE), Some(64));
    }
}
