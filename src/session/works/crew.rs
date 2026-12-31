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
use kernel::{Host, JobRun, Overdue, StopFlag, Unawaited};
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
    /// Сколько ждать после веления остановиться и сколько — пока на место встаёт один файл.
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
    /// Чего от него ждут и с какого мига. Чтение или расчёт длятся сколько угодно, пока не велели остановиться, а это — мгновения.
    awaited: Option<(Overdue, Instant)>,
}

impl Busy {
    fn awaited(&self) -> Option<Overdue> {
        if self.stop.is_raised() {
            return Some(Overdue::Stop);
        }
        // Зависнуть диск может и на переезде.
        self.stop.moving().map(Overdue::Move)
    }
}

/// Тот, на кого вышло всё терпение, работа, на которой он стоит, и чего от него не дождались.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stuck {
    hand: Hand,
    pub job: JobId,
    overdue: Overdue,
}

/// Что заметил смотритель.
pub(super) struct Looked {
    /// Кого, похоже, больше не ждать. Пока смотрели, он мог и сдвинуться, поэтому решает ядро: [`Crew::give_up_on_all`].
    pub stuck: Vec<Stuck>,
    /// Когда посмотреть снова. `None` — никого не ждут.
    pub again_in: Option<Duration>,
}

#[derive(Default)]
struct Hands {
    /// Последний выданный номер.
    last: u64,
    places: Vec<Place>,
    /// Программа заканчивает: ни потоков, ни помощников больше не заводят.
    is_closing: bool,
}

pub(super) struct Crew {
    at_once: AtOnce,
    /// Кому в этом ряду есть чем заняться.
    posts: Vec<Post>,
    /// Терпение к тем, кто не останавливается.
    wait: Duration,
    /// Больше потоков не бывает, сколько бы их ни зависло.
    most: usize,
    hands: Mutex<Hands>,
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
            hands: Mutex::default(),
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
        let hands = self.hands();
        let places = &hands.places;
        let mut posts = self.posts.iter().copied();
        posts
            .find(|own| serving(places, *own) < hands_at(self.at_once, *own))
            .filter(|_| places.len() < self.most && !hands.is_closing)
    }

    fn hands(&self) -> MutexGuard<'_, Hands> {
        self.hands.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn join(&self, post: Post) -> Hand {
        let mut hands = self.hands();
        hands.last += 1;
        let hand = Hand(hands.last);
        hands.places.push(Place {
            hand,
            post,
            busy: None,
            is_left: false,
        });
        hand
    }

    pub fn leave(&self, hand: Hand) {
        self.hands().places.retain(|place| place.hand != hand);
    }

    /// Поток взялся за работу. Ответ — где записывать помощников, которых она заведёт.
    pub fn begin(&self, hand: Hand, run: &JobRun) -> Arc<Helpers> {
        let helpers = Arc::<Helpers>::default();
        let mut hands = self.hands();
        if hands.is_closing {
            helpers.close();
        }
        if let Some(place) = find(&mut hands.places, hand) {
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
        let mut hands = self.hands();
        let Some(place) = find(&mut hands.places, hand) else {
            return false;
        };
        place.busy = None;
        !place.is_left
    }

    /// Программа заканчивает: остановиться всем уже велено, и новых ни потоков, ни помощников больше не будет.
    pub fn close(&self) {
        self.hands().is_closing = true;
        self.helpers().iter().for_each(|own| own.close());
    }

    /// Убивает помощников, которые так и не ушли. Переживи они программу, видеокарту и файлы держал бы процесс, которого никто не знает.
    pub fn kill_helpers(&self) {
        for own in self.helpers() {
            own.kill_all();
        }
    }

    /// Помощники всех, кто сейчас работает, и брошенных тоже. Убивают их без замка ряда.
    fn helpers(&self) -> Vec<Arc<Helpers>> {
        let hands = self.hands();
        let busy = hands.places.iter().filter_map(|place| place.busy.as_ref());
        busy.map(|busy| Arc::clone(&busy.helpers)).collect()
    }

    /// Ждут ли здесь ещё кого-нибудь.
    pub fn awaits_anyone(&self) -> bool {
        self.hands().places.iter().any(|place| !place.is_left)
    }

    /// Кончает работу без того, кто на ней стоит, и место его отдаёт другому. `false` — он успел сдвинуться: готовое встало на место, и работа идёт дальше, а он при
    /// ней и под присмотром.
    fn give_up_on(&self, host: &Host, stuck: Stuck) -> bool {
        if host.stop_waiting_for_job(stuck.job, stuck.overdue) == Unawaited::GoesOn {
            return false;
        }
        let mut hands = self.hands();
        let place = find(&mut hands.places, stuck.hand);
        let busy = place.and_then(|place| Some((&mut place.is_left, place.busy.as_ref()?)));
        match busy {
            Some((is_left, busy)) if busy.job == stuck.job => {
                *is_left = true;
                // Ждать их теперь некому.
                busy.helpers.kill_all();
                true
            }
            // Вернулся сам, пока работу кончали.
            _ => false,
        }
    }

    /// Бросает тех, кого [`look`](Self::look) счёл зависшими, если ядро согласно. Кто сдвинулся, стоит теперь на другом, и зависнуть может там: его срок считают сразу,
    /// потому что разбудить ради него будет некому. Ответ — чьи работы бросили и когда посмотреть снова.
    pub fn give_up_on_all(
        &self,
        host: &Host,
        mut looked: Looked,
        now: Instant,
    ) -> (Vec<JobId>, Option<Duration>) {
        let mut abandoned = Vec::new();
        loop {
            let mut has_moved = false;
            for stuck in looked.stuck {
                if self.give_up_on(host, stuck) {
                    abandoned.push(stuck.job);
                } else {
                    has_moved = true;
                }
            }
            if !has_moved {
                return (abandoned, looked.again_in);
            }
            looked = self.look(now);
        }
    }

    /// Есть ли у этого потока место. Уходя, он его отдаёт.
    pub fn has(&self, hand: Hand) -> bool {
        self.hands().places.iter().any(|place| place.hand == hand)
    }

    #[cfg(test)]
    pub fn is_busy(&self, post: Post) -> bool {
        let hands = self.hands();
        let mut own = hands.places.iter().filter(|place| place.post == post);
        own.any(|place| place.busy.is_some())
    }

    /// Чем занят тот, кто сдаёт отложенное.
    #[cfg(test)]
    pub fn handed_in(&self) -> Option<JobId> {
        let hands = self.hands();
        let mut own = hands
            .places
            .iter()
            .filter(|place| place.post == Post::HandsIn);
        own.find_map(|place| Some(place.busy.as_ref()?.job))
    }

    /// Под какими номерами ходят те, кого ещё ждут.
    #[cfg(test)]
    pub fn awaited(&self) -> Vec<Hand> {
        let hands = self.hands();
        let here = hands.places.iter().filter(|place| !place.is_left);
        here.map(|place| place.hand).collect()
    }

    /// Есть ли здесь кому работать. Место зависшего, на которое вот-вот встанет новый, — тоже руки: отказывать из-за мига между ними незачем.
    pub fn serves(&self, post: Post) -> bool {
        let places = &self.hands().places;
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
        let places = &mut self.hands().places;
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
            if left.is_zero() && awaited == Overdue::Stop && busy.helpers.kill_all() {
                // Ждал он, скорее всего, помощника, а того больше нет: времени на то, чтобы опомниться, — столько же.
                busy.awaited = Some((awaited, now));
                left = self.wait;
            }
            if left.is_zero() {
                looked.stuck.push(Stuck {
                    hand: place.hand,
                    job: busy.job,
                    overdue: awaited,
                });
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
