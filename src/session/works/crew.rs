//! Кто в ряду чем занят и кого перестали ждать.
//!
//! Остановиться работе велят флагом, но чтение, зависшее внутри системы, его не увидит: пропал сетевой диск — и поток стоит, пока тот не
//! вернётся. Ждать его вместе со всей очередью незачем. Такую работу кончают без него, а на его место встаёт новый поток. Зависший
//! отзовётся — уйдёт. Новых заводят не без конца: каждый зависший держит память, и пока не уйдёт хоть один, место пустует.
//!
//! Ждёт поток помощника — сначала убивают помощника: поток после этого обычно возвращается сам.
use super::{
    craft::Occupation,
    helpers::Helpers,
    row::{AtOnce, Staff},
};
use kernel::{JobRun, StopFlag};
use protocol::JobId;
use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Сколько терпеть тех, кто не останавливается.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patience {
    /// Сколько ждать после веления остановиться и сколько — пока готовое встаёт на место.
    pub wait: Duration,
    /// Скольких зависших разом заменять новыми потоками.
    pub replaced: usize,
}

/// Поток ряда по его номеру.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Hand(u64);

/// Чем занимается поток ряда.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Post {
    /// Делает работы этого рода.
    Does(Occupation),
    /// Сдаёт готовое, которое не взяли сразу. Отдельный поток: работа того же рода, которая спит или считает час, чужой итог не задержит.
    HandsIn,
}

impl Post {
    /// Имя потока.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Does(occupation) => occupation.name(),
            Self::HandsIn => "works-hand-in",
        }
    }
}

struct Place {
    hand: Hand,
    post: Post,
    busy: Option<Busy>,
    /// Его больше не ждут, и место его занимает другой.
    is_left: bool,
}

struct Busy {
    job: JobId,
    stop: StopFlag,
    helpers: Arc<Helpers>,
    /// Чего от него ждут и с какого мига.
    awaited: Option<(Awaited, Instant)>,
}

/// Чего ждут от потока. Чтение или расчёт длятся сколько угодно, пока не велели остановиться, а это — мгновения.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Awaited {
    ToStop,
    /// Поставит на место готовое, вот это по счёту: зависнуть диск может и на переезде.
    ToPublish(u64),
}

impl Busy {
    fn awaited(&self) -> Option<Awaited> {
        if self.stop.is_raised() {
            return Some(Awaited::ToStop);
        }
        self.stop.publishing().map(Awaited::ToPublish)
    }
}

/// Что заметил смотритель.
pub(super) struct Looked {
    /// Работы тех, кого с этого мига не ждут: их пора кончать.
    pub stuck: Vec<JobId>,
    /// Когда посмотреть снова. `None` — никого не ждут.
    pub again_in: Option<Duration>,
}

pub(super) struct Crew {
    at_once: AtOnce,
    /// Кому в этом ряду есть чем заняться.
    posts: Vec<Post>,
    /// Терпение к тем, кто не останавливается.
    wait: Duration,
    /// Больше потоков не бывает, сколько бы их ни зависло.
    most: usize,
    /// Последний выданный номер и сами потоки.
    places: Mutex<(u64, Vec<Place>)>,
    /// Система не дала нового потока: места есть, а занять их некому.
    is_denied: AtomicBool,
}

impl Crew {
    pub fn new(staff: &Staff, occupations: impl IntoIterator<Item = Occupation>) -> Self {
        let posts = occupations.into_iter().map(Post::Does);
        let posts: Vec<Post> = posts.chain([Post::HandsIn]).collect();
        let full: usize = posts.iter().map(|own| hands_at(staff.at_once, *own)).sum();
        Self {
            at_once: staff.at_once,
            posts,
            wait: staff.patience.wait,
            most: full + staff.patience.replaced,
            places: Mutex::default(),
            is_denied: AtomicBool::new(false),
        }
    }

    pub fn posts(&self) -> &[Post] {
        &self.posts
    }

    /// Сколько ждать того, кто не отвечает.
    pub const fn patience(&self) -> Duration {
        self.wait
    }

    /// Где не хватает рук. `None` — везде хватает, или больше потоков заводить нельзя.
    pub fn short_of(&self) -> Option<Post> {
        let (_, places) = &*self.places();
        let mut posts = self.posts.iter().copied();
        posts
            .find(|own| serving(places, *own) < hands_at(self.at_once, *own))
            .filter(|_| places.len() < self.most)
    }

    fn places(&self) -> MutexGuard<'_, (u64, Vec<Place>)> {
        self.places.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn join(&self, post: Post) -> Hand {
        let (last, places) = &mut *self.places();
        *last += 1;
        let hand = Hand(*last);
        places.push(Place {
            hand,
            post,
            busy: None,
            is_left: false,
        });
        hand
    }

    pub fn leave(&self, hand: Hand) {
        self.places().1.retain(|place| place.hand != hand);
    }

    /// Поток взялся за работу. Ответ — где записывать помощников, которых она заведёт.
    pub fn begin(&self, hand: Hand, run: &JobRun) -> Arc<Helpers> {
        let helpers = Arc::<Helpers>::default();
        if let Some(place) = find(&mut self.places().1, hand) {
            place.busy = Some(Busy {
                job: run.id(),
                stop: run.stop_flag(),
                helpers: Arc::clone(&helpers),
                awaited: None,
            });
        }
        helpers
    }

    /// Поток отозвался. `false` — пора уходить: его больше не ждали, и на его месте другой или вот-вот встанет.
    pub fn end(&self, hand: Hand) -> bool {
        let (_, places) = &mut *self.places();
        let Some(place) = find(places, hand) else {
            return false;
        };
        place.busy = None;
        !place.is_left
    }

    pub fn is_left(&self, hand: Hand) -> bool {
        let (_, places) = &*self.places();
        places
            .iter()
            .any(|place| place.hand == hand && place.is_left)
    }

    #[cfg(test)]
    pub fn is_busy(&self, post: Post) -> bool {
        let (_, places) = &*self.places();
        let mut own = places.iter().filter(|place| place.post == post);
        own.any(|place| place.busy.is_some())
    }

    /// Чем занят тот, кто сдаёт отложенное.
    #[cfg(test)]
    pub fn handed_in(&self) -> Option<JobId> {
        let (_, places) = &*self.places();
        let mut own = places.iter().filter(|place| place.post == Post::HandsIn);
        own.find_map(|place| Some(place.busy.as_ref()?.job))
    }

    /// Под какими номерами ходят те, кого ещё ждут.
    #[cfg(test)]
    pub fn hands(&self) -> Vec<Hand> {
        let (_, places) = &*self.places();
        let here = places.iter().filter(|place| !place.is_left);
        here.map(|place| place.hand).collect()
    }

    /// Есть ли здесь кому работать. Место зависшего, на которое вот-вот встанет новый, — тоже руки: отказывать из-за мига между ними незачем.
    pub fn serves(&self, post: Post) -> bool {
        let (_, places) = &*self.places();
        let can_grow = places.len() < self.most && !self.is_denied.load(Ordering::Acquire);
        serving(places, post) > 0 || can_grow
    }

    /// Дала ли система поток, когда просили в последний раз.
    pub fn set_denied(&self, is_denied: bool) {
        self.is_denied.store(is_denied, Ordering::Release);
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
            let Some(awaited) = busy.awaited() else {
                busy.awaited = None;
                continue;
            };
            // Прошлое ожидание к новому не относится: кусок за куском ставят на место и час подряд.
            let known = busy.awaited.filter(|(known, _)| *known == awaited);
            let (_, since) = *busy.awaited.insert(known.unwrap_or((awaited, now)));
            let mut left = self.wait.saturating_sub(now.duration_since(since));
            if left.is_zero() && busy.helpers.kill_all() {
                // Ждал он, скорее всего, помощника, а того больше нет: времени на то, чтобы опомниться, — столько же.
                busy.awaited = Some((awaited, now));
                left = self.wait;
            }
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

/// Сколько потоков здесь ещё работают.
fn serving(places: &[Place], post: Post) -> usize {
    let own = places.iter();
    own.filter(|place| place.post == post && !place.is_left)
        .count()
}

/// Сколько их должно быть.
const fn hands_at(at_once: AtOnce, post: Post) -> usize {
    match post {
        Post::Does(occupation) => at_once.of(occupation),
        Post::HandsIn => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::ClientSettings;

    /// Зависшего уже не ждут, а новый на его место ещё не встал. Просьбу, которая пришла в этот миг, берут. Не дала система потока — отказывают.
    #[test]
    fn a_place_about_to_be_filled_still_serves() {
        let crew = Crew::new(&ClientSettings::default().staff(), [Occupation::Files]);
        let files = Post::Does(Occupation::Files);
        assert_eq!(crew.short_of(), Some(files));
        assert!(crew.serves(files));
        crew.set_denied(true);
        assert!(!crew.serves(files));
        crew.join(files);
        assert!(crew.serves(files), "этот поток уже есть");
    }
}
