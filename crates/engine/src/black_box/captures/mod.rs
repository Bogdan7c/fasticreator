//! Глубокий захват: снимки кадров и звука вокруг происшествия, рядом с его записями.
//!
//! ```text
//! заказ ─► рисовальщик снимает в том же кадре ─► кадр показан ─► снимки ждут на видеокарте ─► поток снимков читает их фоновой
//!          полосой ─► рекордер держит рядом с происшествием ─► отчёт, если человек попросит
//! ```
//!
//! Включается только явно: рукой, просьбой программы с правом `read_deep` или бедой, на которую человек это разрешил. Пока
//! никто не просил, заказа нет, рисовальщик ничего не снимает, а потоков съёмки не существует.
//!
//! Кадр, звук и документ захвата не ждут. Не успели или не поместилось — снимка нет, и это посчитано и записано.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `desk` | Кого снимают и что держат наготове: решения без потоков и видеокарты |
//! | `front` | Что из этих решений нужно окну на каждом кадре: лежит отдельно, чтобы показ не ждал |
//! | `tape` | Когда нужна лента звука и кто за ней идёт |
//! | `lane` | Кто читает снятое: у снимков и у звука потоки свои |
//! | `guarded` | Замок, взятия которого проверки считают |
//! | `describe` | Как прочесть снимок без программы |
//! | `journal` | Что об этом говорит журнал |
mod describe;
mod desk;
mod front;
mod guarded;
mod journal;
mod lane;
mod tape;
#[cfg(test)]
mod tests;

pub use desk::{CaptureWish, FrameClient, Screen, Shows, Whose};
pub use journal::{REFUSED, TAKEN};

use desk::{Desk, Shown, Wanted};
use front::Front;
use guarded::Guarded;
use lane::{Errand, Lane};
use media_engine::snaps::{FrameSnaps, HeardSound, SnapOrder, SnapRefusal, Stretch};
use recorder::{
    CapturePoint, CaptureRefused, Captured, Captures as Settings, FlightRecorder, FragmentId,
    PinRefused, Pinned, WhoCaptures,
};
use serde::Serialize;
use std::{
    collections::BTreeSet,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, PoisonError, Weak},
    thread,
    time::{Duration, Instant},
};
use trace::{FrameTrace, Moment, Recorder, Window};

/// Почему снимка нет. Числа не переставляют: по ним читают и старые записи.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// Отведённая память занята.
    NoRoom = 1,
    /// Видеокарта отказала или не собрался шейдер снимка.
    CardFailed = 2,
    /// Поток съёмки не успевает за кадрами.
    Behind = 3,
    /// Содержимое такого вида захватывать не разрешено.
    NotAllowed = 4,
    /// Происшествия, ради которого снимали, уже нет.
    IncidentGone = 5,
    /// Сама съёмка упала, и начатое пропало. Следующая начнётся заново.
    Crashed = 6,
}

impl From<SnapRefusal> for Refusal {
    fn from(why: SnapRefusal) -> Self {
        match why {
            SnapRefusal::NoRoom => Self::NoRoom,
            SnapRefusal::Failed => Self::CardFailed,
        }
    }
}

impl From<CaptureRefused> for Refusal {
    fn from(why: CaptureRefused) -> Self {
        match why {
            CaptureRefused::NotAllowed => Self::NotAllowed,
            CaptureRefused::NoRoom => Self::NoRoom,
            CaptureRefused::IncidentGone => Self::IncidentGone,
        }
    }
}

/// Идёт ли съёмка и чего она стоит.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CaptureStatus {
    /// Последние кадры держат наготове: у следующего происшествия будет снято и то, что было до него.
    pub is_ready: bool,
    /// Сколько происшествий снимают прямо сейчас.
    pub taking: usize,
    /// Сколько кадров ждёт наготове и сколько видеопамяти занимают снимки, которые ещё не прочитаны, у кого бы они ни лежали.
    pub ready_frames: usize,
    pub card_bytes: u64,
    /// Сколько снимков не получилось и почему последний.
    pub refused: u64,
    pub last_refusal: Option<Refusal>,
}

/// Просьба окну взять новый заказ: на паузе оно спит.
type Wake = Arc<dyn Fn() + Send + Sync>;

/// Съёмка. Копии — одна и та же.
#[derive(Clone, Default)]
pub struct Captures(Option<Arc<Shared>>);

struct Shared {
    /// Решения. Под этим замком только считают: ни лент, ни снимков под ним не заводят и не отпускают.
    desk: Guarded<Desk>,
    /// Что из них нужно окну на каждом кадре.
    front: Front,
    moved: Condvar,
    state: Guarded<State>,
    flight: Weak<FlightRecorder>,
    journal: Recorder,
    /// Что случится, пока заводят или удлиняют ленту звука: здесь проверка показывает кадры.
    #[cfg(test)]
    while_making: Guarded<Interruption>,
    /// Что случится посреди чтения снимка: здесь проверка изображает занятую видеокарту.
    #[cfg(test)]
    while_reading: Guarded<Interruption>,
}

#[cfg(test)]
type Interruption = Option<Box<dyn FnOnce() + Send>>;

#[derive(Default)]
struct State {
    /// Какие потоки съёмки сейчас есть.
    working: BTreeSet<Lane>,
    is_closing: bool,
    wake: Option<Wake>,
}

impl Captures {
    pub(super) fn over(
        flight: &Arc<FlightRecorder>,
        journal: Recorder,
        settings: Settings,
    ) -> Self {
        let shared = Arc::new(Shared {
            desk: Guarded::new(Desk::new(settings)),
            front: Front::default(),
            moved: Condvar::new(),
            state: Guarded::default(),
            flight: Arc::downgrade(flight),
            journal,
            #[cfg(test)]
            while_making: Guarded::default(),
            #[cfg(test)]
            while_reading: Guarded::default(),
        });
        // Стол мог решить что-то уже по одним настройкам.
        shared.change(|_, _| {});
        Self(Some(shared))
    }

    /// Рекордер закрепил фрагмент. Зовут посреди его прохода: спрашивать его здесь нельзя.
    pub(super) fn trouble(&self, pinned: Pinned) {
        // Просьба снять закрепляет миг сама и сама же начинает съёмку: клиенту нужны его кадры, а не то, что велят настройки окну.
        if pinned.captures == WhoCaptures::WhoeverPinned {
            return;
        }
        let shared = self.0.as_ref();
        let shared = shared.filter(|own| own.desk.lock().answers(pinned.fired));
        if let Some(shared) = shared {
            shared.begin(pinned.fragment, pinned.fired.at, &CaptureWish::default());
        }
    }

    /// Рукоятка для того, кого держит сам рекордер: держать его в ответ она не станет.
    pub(super) fn downgrade(&self) -> WeakCaptures {
        WeakCaptures(self.0.as_ref().map(Arc::downgrade))
    }

    pub(super) fn apply(&self, settings: &Settings) {
        if let Some(shared) = &self.0 {
            shared.change(|desk, _| desk.apply(settings.clone()));
            // Будят и тогда, когда заказа не стало: иначе спящее окно держало бы прежний.
            shared.wake();
        }
    }

    /// У программы есть окно: снимают то, что в нём, а `wake` зовут, когда появился новый заказ.
    pub fn attach_window(&self, wake: impl Fn() + Send + Sync + 'static) {
        if let Some(shared) = &self.0 {
            shared.state.lock().wake = Some(Arc::new(wake));
            shared.front.attach_window();
            shared.change(|desk, _| desk.look_at(shared.front.seen()));
        }
    }

    pub fn has_window(&self) -> bool {
        let shared = self.0.as_ref();
        shared.is_some_and(|shared| shared.front.seen().is_some())
    }

    /// Что снимать в следующих кадрах окна и в звуке. `None` — ничего.
    pub fn order(&self) -> Option<Arc<SnapOrder>> {
        self.0.as_ref()?.front.order()
    }

    /// Что снимать в кадре, который попросил клиент. `None` — ничего: съёмка окна чужих кадров не берёт.
    pub fn order_for(&self, asked: FrameClient) -> Option<Arc<SnapOrder>> {
        let shared = self.0.as_ref()?;
        // Никого не снимают — и спрашивать не о чем.
        let is_idle = !shared.front.is_awaited();
        (!is_idle).then(|| shared.desk.lock().order_for(asked))?
    }

    /// Окно показало кадр или стоит на прежнем. Зовут на каждый кадр, который вывод принял. Пока никого не снимают, не берёт ни одного
    /// замка, а во время съёмки — только замок решений.
    pub fn window_shows(&self, shows: Shows, screen: Screen) {
        let Some(shared) = &self.0 else {
            return;
        };
        let is_taken = match &shows {
            Shows::TheSame => None,
            Shows::New(snaps) => Some(snaps.is_some()),
        };
        if shared.front.see(screen, is_taken) {
            shared.change(|desk, now| desk.window_shows(shows, screen, now));
        }
    }

    /// Снимают ли что-нибудь прямо сейчас. Спрашивают на каждом кадре окна.
    pub fn is_taking(&self) -> bool {
        let shared = self.0.as_ref();
        shared.is_some_and(|shared| shared.front.is_taking())
    }

    /// Клиенту отдали кадр, который он просил. Ничего не ждёт.
    pub fn client_got(&self, snaps: Option<Arc<FrameSnaps>>, asked: FrameClient) {
        if let (Some(shared), Some(snaps)) = (&self.0, snaps) {
            shared.change(|desk, now| desk.client_got(snaps, asked, now));
        }
    }

    /// Начинает съёмку прямо сейчас и закрепляет для неё происшествие. Кадры до неё будут, только если их держали
    /// наготове.
    pub fn ask(&self, wish: &CaptureWish) -> Result<FragmentId, PinRefused> {
        let shared = self.0.as_ref().ok_or(PinRefused::RecordingIsOff)?;
        let flight = shared.flight.upgrade().ok_or(PinRefused::RecordingIsOff)?;
        let settings = flight.settings();
        // Снимки уходят наружу вместе с записями, а без памяти записей рядом не будет.
        if !settings.memory.enabled {
            return Err(PinRefused::RecordingIsOff);
        }
        let window = Window {
            before: settings.triggers.before,
            after: settings.triggers.after,
        };
        let fired = shared.journal.now();
        let fragment = flight.pin_to_capture(window)?;
        shared.begin(fragment, fired, wish);
        Ok(fragment)
    }

    pub fn status(&self) -> CaptureStatus {
        let Some(shared) = &self.0 else {
            return CaptureStatus::default();
        };
        let desk = shared.desk.lock();
        let (ready_frames, card_bytes) = desk.waiting();
        CaptureStatus {
            is_ready: desk.is_ready(),
            taking: desk.shots(),
            ready_frames,
            card_bytes,
            refused: desk.refused,
            last_refusal: desk.last_refusal,
        }
    }

    /// Бросает начатое. Потока не ждёт: он мог застрять в драйвере.
    pub(super) fn close(&self) {
        if let Some(shared) = &self.0 {
            shared.state.lock().is_closing = true;
            let off = Settings {
                enabled: false,
                ..Settings::default()
            };
            let former = shared.decide(|desk| std::mem::replace(desk, Desk::new(off)));
            drop(former);
            shared.moved.notify_all();
        }
    }
}

pub(super) struct WeakCaptures(Option<Weak<Shared>>);

impl WeakCaptures {
    /// Захвата уже нет — рукоятка, которая ничего не снимает.
    pub fn upgrade(&self) -> Captures {
        Captures(self.0.as_ref().and_then(Weak::upgrade))
    }
}

/// Что решили за столом.
struct Decided<Answer> {
    answer: Answer,
    is_order_new: bool,
    /// Каким потокам съёмки есть что делать.
    work: [Option<Lane>; Lane::ALL.len()],
}

/// Что потоку съёмки делать дальше.
enum ServeNext {
    GoOn,
    Leave,
}

impl Shared {
    fn begin(self: &Arc<Self>, fragment: FragmentId, fired: Moment, wish: &CaptureWish) {
        self.change(|desk, now| desk.begin(fragment, fired, now, wish));
    }

    /// Меняет стол, а потом зовёт тех, кому после этого есть что делать: потоки съёмки и окно, которое на паузе спит и нового заказа
    /// само не увидит.
    fn change(self: &Arc<Self>, change: impl FnOnce(&mut Desk, Moment)) {
        let now = self.journal.now();
        let mut decided = self.decide(|desk| {
            if !desk.awaits_the_window() {
                // Окно говорило не со столом: он догоняет. Сперва зовёт, потом смотрит — иначе показанное между этими двумя пропало бы.
                self.front.call();
                desk.look_at(self.front.seen());
            }
            change(desk, now);
            desk.tape_to_make()
        });
        let mut is_order_new = decided.is_order_new;
        // Пока ходили за одной лентой, её могли попросить ещё длиннее.
        while let Some(wanted) = decided.answer.take() {
            #[cfg(test)]
            interrupt(&self.while_making);
            let made = wanted.make();
            decided = self.decide(|desk| {
                desk.give_tape(made);
                desk.tape_to_make()
            });
            is_order_new |= decided.is_order_new;
        }
        for lane in decided.work.into_iter().flatten() {
            self.work(lane);
        }
        if is_order_new {
            self.wake();
        }
    }

    /// Решает за столом и тут же кладёт готовое туда, где его берёт окно. Лишнее освобождает уже без замка.
    fn decide<Answer>(&self, decide: impl FnOnce(&mut Desk) -> Answer) -> Decided<Answer> {
        let mut desk = self.desk.lock();
        let answer = decide(&mut desk);
        let published = self.front.publish(&desk);
        let work = Lane::ALL.map(|lane| desk.has_work(lane).then_some(lane));
        let spent = desk.take_spent();
        drop(desk);
        drop((spent, published.former));
        Decided {
            answer,
            is_order_new: published.is_order_new,
            work,
        }
    }

    fn wake(&self) {
        let wake = self.state.lock().wake.clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Зовёт поток съёмки, а если его ещё нет — заводит.
    fn work(self: &Arc<Self>, lane: Lane) {
        let mut state = self.state.lock();
        if state.is_closing {
            return;
        }
        if !state.working.contains(&lane) {
            let own = Arc::clone(self);
            let started = thread::Builder::new()
                .name(lane.thread_name().into())
                .spawn(move || own.serve(lane));
            match started {
                Ok(_) => {
                    state.working.insert(lane);
                }
                Err(error) => eprintln!("black box: съёмка не началась: {error}"),
            }
        }
        drop(state);
        self.moved.notify_all();
    }

    /// Читает снятое и отдаёт его рекордеру. Поток уходит, когда читать больше нечего. Упав, он бросает начатое, но не себя: иначе
    /// съёмок не было бы до перезапуска программы, а окно писало бы, что они идут.
    fn serve(&self, lane: Lane) {
        loop {
            match catch_unwind(AssertUnwindSafe(|| self.do_next(lane))) {
                Ok(ServeNext::GoOn) => {}
                Ok(ServeNext::Leave) => return,
                Err(_) => {
                    eprintln!("black box: съёмка упала, начатое брошено");
                    let now = self.journal.now();
                    self.decide(|desk| desk.abandon(lane, now));
                }
            }
        }
    }

    fn do_next(&self, lane: Lane) -> ServeNext {
        let mut desk = self.desk.lock();
        desk.settle(self.journal.now());
        let published = self.front.publish(&desk);
        let spent = desk.take_spent();
        if !spent.is_empty() || published.former.is_some() {
            drop(desk);
            drop((spent, published));
            return ServeNext::GoOn;
        }
        if let Some(errand) = desk.next_errand(lane) {
            let window = desk.sound_window();
            let are_frames = lane == Lane::Frames;
            desk.is_reading |= are_frames;
            drop(desk);
            self.fulfil(errand, window);
            if are_frames {
                self.desk.lock().is_reading = false;
            }
            return ServeNext::GoOn;
        }
        let Some(deadline) = desk.next_deadline(lane) else {
            // Знак «потока нет» подаётся под тем же замком, под которым кладут работу: потерять её нельзя.
            self.state.lock().working.remove(&lane);
            return ServeNext::Leave;
        };
        let left = deadline.since(self.journal.now()).unwrap_or_default();
        // Самую малость позже срока: ровно в срок он ещё не прошёл бы.
        let left = left + Duration::from_millis(1);
        drop(
            self.moved
                .wait_timeout(desk, left)
                .unwrap_or_else(PoisonError::into_inner),
        );
        ServeNext::GoOn
    }

    fn fulfil(&self, errand: Errand, window: (Duration, Duration)) {
        match errand {
            Errand::Frame { shown, of } => self.keep_frame(&shown, &of),
            Errand::Sound { tape, of, fired } => {
                let heard = tape.heard();
                let missed = heard.missed;
                let moment = |at| self.journal.moment(at);
                for (stretch, until) in around(heard, moment, fired, window) {
                    let piece = describe::sound(&stretch, missed, until);
                    self.keep(piece, &BTreeSet::from([of]), FrameTrace::UNKNOWN);
                }
            }
            #[cfg(test)]
            Errand::Crash => panic!("проверка роняет поток съёмки"),
        }
    }

    fn keep_frame(&self, shown: &Shown, of: &[Wanted]) {
        let snaps = &shown.snaps;
        #[cfg(test)]
        interrupt(&self.while_reading);
        let read = match snaps.read() {
            Ok(read) => read,
            Err(error) => {
                eprintln!("black box: снимки кадра не прочитаны: {error}");
                let refusal = (CapturePoint::Frame, Refusal::CardFailed);
                return self.desk.lock().refuse(refusal.0, refusal.1, snaps.frame);
            }
        };
        for (snap, content) in snaps.pieces.iter().zip(read) {
            let point = describe::point_of(snap.point);
            let of = of.iter().filter(|wanted| wanted.takes(point, &snap.clip));
            let of: BTreeSet<FragmentId> = of.map(|wanted| wanted.fragment).collect();
            if !of.is_empty() {
                let piece = describe::picture(shown, snap, content);
                self.keep(piece, &of, snaps.frame);
            }
        }
    }

    fn keep(&self, piece: Captured, of: &BTreeSet<FragmentId>, frame: FrameTrace) {
        let (point, bytes) = (piece.note.point, piece.content.len() as u64);
        let Some(flight) = self.flight.upgrade() else {
            return;
        };
        match flight.keep_captured(piece, of) {
            Ok(()) => journal::taken(point, bytes, frame),
            Err(why) => self.desk.lock().refuse(point, why.into(), frame),
        }
    }
}

#[cfg(test)]
fn interrupt(with: &Guarded<Interruption>) {
    let act = with.lock().take();
    if let Some(act) = act {
        act();
    }
}

/// Вырезает из снятого звук вокруг события, и к каждому отрезку — когда свели его последний отсчёт. Отрезки по разные стороны тишины не
/// склеивает: звук, который кончился паузой за минуту до беды, — это не звук перед ней. Пусто — тогда ничего не звучало.
fn around(
    heard: HeardSound,
    moment: impl Fn(Instant) -> Moment,
    fired: Moment,
    (before, after): (Duration, Duration),
) -> Vec<(Stretch, Moment)> {
    let cut = |mut stretch: Stretch| {
        let until = moment(stretch.until);
        let channels = stretch.format.channels.max(1) as usize;
        let frames = stretch.samples.len() / channels;
        let of = |length: Duration| {
            let frames = length.as_secs_f64() * f64::from(stretch.format.sample_rate);
            frames.round() as usize
        };
        // Отрезок кончился раньше, чем началось нужное время.
        let wanted = of(until.since(fired - before)?);
        // Что свели уже после нужного времени.
        let extra = until.since(fired + after).map_or(0, of);
        let kept = frames.saturating_sub(wanted)..frames.checked_sub(extra)?;
        if kept.is_empty() {
            return None;
        }
        stretch.samples = stretch.samples[kept.start * channels..kept.end * channels].to_vec();
        Some((stretch, until.min(fired + after)))
    };
    heard.stretches.into_iter().filter_map(cut).collect()
}

/// Сколько ждать начатого: для проверок, которым нужен готовый снимок.
#[cfg(any(test, feature = "test-support"))]
impl Captures {
    /// Сколько раз брали замки захвата, все вместе.
    pub fn locks_taken(&self) -> usize {
        self.0.as_ref().map_or(0, |shared| {
            shared.desk.taken() + shared.state.taken() + shared.front.locks_taken()
        })
    }

    pub fn wait_until_done(&self, patience: Duration) -> bool {
        let until = std::time::Instant::now() + patience;
        while std::time::Instant::now() < until {
            let is_done = self.0.as_ref().is_none_or(|shared| {
                let is_idle = {
                    let desk = shared.desk.lock();
                    desk.errands.is_empty() && desk.shots() == 0
                };
                is_idle && shared.state.lock().working.is_empty()
            });
            if is_done {
                return true;
            }
            thread::sleep(Duration::from_millis(2));
        }
        false
    }
}
