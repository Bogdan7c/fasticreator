//! Кто в ряду чем занят и кого перестали ждать.
//!
//! Остановиться работе велят флагом, но чтение, зависшее внутри системы, его не увидит: пропал сетевой диск — и поток стоит, пока тот не
//! вернётся. Ждать его вместе со всей очередью незачем. Такую работу кончают без него, а на его место встаёт новый поток. Зависший
//! отзовётся — уйдёт сам или вернётся на место, если оно пустует. Новых заводят не без конца: каждый зависший держит память.
use super::{
    craft::Occupation,
    row::{AtOnce, Staff},
};
use kernel::{JobRun, StopFlag};
use protocol::JobId;
use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Сколько терпеть тех, кто не останавливается.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patience {
    /// Сколько ждать после веления остановиться.
    pub wait: Duration,
    /// Скольких зависших разом заменять новыми потоками.
    pub replaced: usize,
}

/// Поток ряда по его номеру.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Hand(u64);

struct Place {
    hand: Hand,
    occupation: Occupation,
    busy: Option<Busy>,
    /// Его больше не ждут, и место его занимает другой.
    is_left: bool,
}

struct Busy {
    job: JobId,
    stop: StopFlag,
    /// Когда заметили, что ему велено остановиться.
    told_at: Option<Instant>,
}

/// Что заметил смотритель.
pub(super) struct Looked {
    /// Работы тех, кого с этого мига не ждут: их пора кончать.
    pub stuck: Vec<JobId>,
    /// Когда посмотреть снова. `None` — никого не останавливают.
    pub again_in: Option<Duration>,
}

pub(super) struct Crew {
    at_once: AtOnce,
    /// Кому в этом ряду есть чем заняться.
    occupations: Vec<Occupation>,
    /// Терпение к тем, кто не останавливается.
    wait: Duration,
    /// Больше потоков не бывает, сколько бы их ни зависло.
    most: usize,
    /// Последний выданный номер и сами потоки.
    places: Mutex<(u64, Vec<Place>)>,
}

impl Crew {
    pub fn new(staff: &Staff, occupations: Vec<Occupation>) -> Self {
        let full: usize = occupations.iter().map(|own| staff.at_once.of(*own)).sum();
        Self {
            at_once: staff.at_once,
            occupations,
            wait: staff.patience.wait,
            most: full + staff.patience.replaced,
            places: Mutex::default(),
        }
    }

    /// Роды занятости, которым не хватает рук. Зовут, пока ответ не опустеет или потока не взять.
    pub fn short_of(&self) -> Option<Occupation> {
        let (_, places) = &*self.places();
        let mut occupations = self.occupations.iter().copied();
        occupations
            .find(|own| self.is_short(places, *own))
            .filter(|_| places.len() < self.most)
    }

    fn places(&self) -> MutexGuard<'_, (u64, Vec<Place>)> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_short(&self, places: &[Place], occupation: Occupation) -> bool {
        serving(places, occupation) < self.at_once.of(occupation)
    }

    pub fn join(&self, occupation: Occupation) -> Hand {
        let (last, places) = &mut *self.places();
        *last += 1;
        let hand = Hand(*last);
        places.push(Place {
            hand,
            occupation,
            busy: None,
            is_left: false,
        });
        hand
    }

    pub fn leave(&self, hand: Hand) {
        self.places().1.retain(|place| place.hand != hand);
    }

    pub fn begin(&self, hand: Hand, run: &JobRun) {
        if let Some(place) = find(&mut self.places().1, hand) {
            place.busy = Some(Busy {
                job: run.id(),
                stop: run.stop_flag(),
                told_at: None,
            });
        }
    }

    /// Поток отозвался. `false` — пора уходить: на его месте уже другой.
    pub fn end(&self, hand: Hand) -> bool {
        let (_, places) = &mut *self.places();
        let has_room = places
            .iter()
            .find(|place| place.hand == hand)
            .is_some_and(|own| !own.is_left || self.is_short(places, own.occupation));
        if let Some(place) = find(places, hand).filter(|_| has_room) {
            place.is_left = false;
            place.busy = None;
        }
        has_room
    }

    pub fn is_left(&self, hand: Hand) -> bool {
        let (_, places) = &*self.places();
        places
            .iter()
            .any(|place| place.hand == hand && place.is_left)
    }

    /// Остался ли хоть кто-то, кто возьмётся за такую работу.
    pub fn serves(&self, occupation: Occupation) -> bool {
        serving(&self.places().1, occupation) > 0
    }

    pub fn look(&self, now: Instant) -> Looked {
        let mut looked = Looked {
            stuck: Vec::new(),
            again_in: None,
        };
        let (_, places) = &mut *self.places();
        for place in places.iter_mut().filter(|place| !place.is_left) {
            let Some(busy) = &mut place.busy else {
                continue;
            };
            if !busy.stop.is_raised() {
                continue;
            }
            let told_at = *busy.told_at.get_or_insert(now);
            let left = self.wait.saturating_sub(now.duration_since(told_at));
            if left.is_zero() {
                place.is_left = true;
                looked.stuck.push(busy.job);
            } else {
                let sooner = looked
                    .again_in
                    .map_or(left, |again: Duration| again.min(left));
                looked.again_in = Some(sooner);
            }
        }
        looked
    }
}

fn find(places: &mut [Place], hand: Hand) -> Option<&mut Place> {
    places.iter_mut().find(|place| place.hand == hand)
}

/// Сколько потоков этого рода ещё берут работу.
fn serving(places: &[Place], occupation: Occupation) -> usize {
    let own = places.iter();
    own.filter(|place| place.occupation == occupation && !place.is_left)
        .count()
}
