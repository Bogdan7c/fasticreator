//! Поток звука: микшер наполняет буфер, звуковая карта забирает из него сама.
use super::{
    Player, Shared,
    session::{PlaybackPhase, SoundReadiness},
    soundtrack::{self, Soundtrack},
};
use crate::{
    audio::{CardReport, PlayedRun, SoftEdge, Tidiness},
    error::Result,
    journal::{self, BlockStory, CurrentWork, SoundWatch, WhyLost},
    snaps::{SoundTape, TapeFormat},
    time::MediaTime,
    timeline::Timeline,
};
use card::{CardHost, Device, SystemCard};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use stock::MixedBlock;
use trace::PlanId;

mod callback;
mod card;
mod dial;
mod intake;
mod pulse;
mod speakers;
#[cfg(any(test, feature = "test-support"))]
pub mod stand;
mod stock;
#[cfg(test)]
mod tests;

pub(super) use speakers::Speakers;

/// Запас готового звука, треть секунды: правка монтажа слышна почти сразу, а заминка диска — нет.
pub const STOCK: Duration = Duration::from_millis(300);
/// Сколько звука накопить до старта.
const PREFILL_SECONDS: f64 = 0.08;
/// Кусок, который микшер готовит за раз, в отсчётах.
pub const BLOCK_FRAMES: usize = 512;
pub(super) const CHANNELS: usize = 2;
/// Как часто досыпать буфер.
const REFILL_INTERVAL: Duration = Duration::from_millis(10);
/// Сколько ждать, пока карта заметит новый запуск.
const FLUSH_TIMEOUT: Duration = Duration::from_millis(300);
/// Причина, которую видит человек, когда поток звуковой карты молчит.
const NO_ANSWER: &str = "карта не отвечает";
/// Как часто открывать пропавшую карту, пока идёт игра. Настройкой не делаем: человек ждёт звука
/// как можно скорее, а чаще спрашивать систему незачем, каждая попытка занимает поток звука.
const REOPEN_INTERVAL: Duration = Duration::from_secs(1);
/// Сколько карта должна отыграть, чтобы прежняя жалоба снялась. Открыться умеет и карта, которая
/// тут же отвалится снова, а жалобу за меньшее время могли и не увидеть.
const CONFIRMATION: Duration = Duration::from_millis(500);

impl Player {
    /// Как звук доходит до карты: пропуски и отсчёт, до которого она дошла. Ничего не забирает:
    /// спрашивать может сколько угодно слушателей.
    pub fn card_report(&self) -> CardReport {
        self.speakers.report()
    }

    /// За сколько звук нарастает при пуске и стихает на паузе и перед прыжком, а клип — когда его
    /// убрали посреди звучания. Действует сразу.
    pub fn set_soft_edge(&self, edge: SoftEdge) {
        self.speakers.set_soft_edge(edge);
    }
}

/// Тело потока звука.
pub(super) fn run(shared: &Shared, speakers: Arc<Speakers>) {
    run_on(&SystemCard, shared, &speakers);
}

fn run_on(host: &impl CardHost, shared: &Shared, speakers: &Speakers) {
    trace::name_thread(&journal::SOUND_THREAD);
    let mut room = SoundRoom::new(host, shared, speakers);
    while let Some(order) = room.next_order() {
        room.fulfil(&order);
    }
    // Проигрыватель закрывают, может быть, прямо посреди игры. Чего видеокарта не доделала, уберёт следующий звук.
    room.soundtrack.tidy_up();
}

/// Убрал ли засыпающий поток звука за последними блоками графов.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rest {
    /// Ещё не пробовал.
    Untried,
    /// Видеокарта ещё считает: поспать немного и заглянуть снова.
    Restless,
    Sound,
}

/// Что играть прямо сейчас.
struct Order {
    timeline: Arc<Timeline>,
    position: MediaTime,
    /// Номер запуска: новый велит начать с `position`.
    start: u64,
    content: u64,
    /// План, по которому собран этот монтаж: по нему в журнале видно, что правка дошла до звука.
    plan: PlanId,
    rate: f64,
    /// Куда чёрный ящик просил складывать сведённое.
    tape: Option<Arc<SoundTape>>,
}

impl Order {
    fn is_audible(&self) -> bool {
        soundtrack::is_audible(self.rate)
    }
}

/// Отчего запуск остался без звука. Внутри — причина для человека.
enum Loss {
    /// Карта сломалась или пропала: её стоит открыть снова.
    Card(String),
    /// Карта молчит, и помочь ей может только новое открытие.
    NoAnswer,
    /// Не вышло свести сам звук. Карта ни при чём: до нового запуска пробовать нечего.
    Mix(String),
}

/// Всё, чем владеет поток звука.
struct SoundRoom<'a, H: CardHost> {
    host: &'a H,
    shared: &'a Shared,
    speakers: &'a Speakers,
    soundtrack: Soundtrack,
    device: Option<Device<H::Stream>>,
    /// Когда карту открывали в последний раз.
    opened_at: Option<Instant>,
    /// Карту потеряли, и её надо вернуть, не дожидаясь человека.
    is_card_wanted: bool,
    /// Человеку показана жалоба на карту.
    has_complained: bool,
    /// Номер запуска, для которого всё готово.
    ready_start: u64,
    content: u64,
    /// О каком плане уже сказано, что его звук отдан карте.
    handed: Option<PlanId>,
    block: MixedBlock,
    /// Внутри какого куска сейчас сводят.
    work: CurrentWork,
    /// Что из счётчиков карты журнал уже знает.
    watch: SoundWatch,
}

impl Loss {
    const fn kind(&self) -> WhyLost {
        match self {
            Self::Card(_) => WhyLost::Failed,
            Self::NoAnswer => WhyLost::Silent,
            Self::Mix(_) => WhyLost::NotMixed,
        }
    }
}

impl<'a, H: CardHost> SoundRoom<'a, H> {
    fn new(host: &'a H, shared: &'a Shared, speakers: &'a Speakers) -> Self {
        let timeline = shared.lock().timeline.clone();
        let soundtrack = Soundtrack::new(timeline);
        Self {
            host,
            shared,
            speakers,
            work: soundtrack.work(),
            watch: SoundWatch::default(),
            soundtrack,
            device: None,
            opened_at: None,
            is_card_wanted: false,
            has_complained: false,
            ready_start: 0,
            content: 0,
            handed: None,
            block: MixedBlock::silent(),
        }
    }

    /// Ждёт, пока игра не понадобится. `None` — проигрыватель закрывают.
    fn next_order(&self) -> Option<Order> {
        let mut rest = Rest::Untried;
        let mut session = self.shared.lock();
        loop {
            if session.shutdown {
                return None;
            }
            session.settle(Instant::now());
            let phase = session.phase();
            let rate = session.rate();
            if let Some(device) = &self.device {
                // На неслышной скорости буфер пуст нарочно, и карте брать из него нечего.
                let is_heard = phase == PlaybackPhase::Playing && soundtrack::is_audible(rate);
                device.control.set_playing(is_heard);
            }
            if matches!(phase, PlaybackPhase::Buffering | PlaybackPhase::Playing) {
                return Some(Order {
                    timeline: session.timeline.clone(),
                    position: session.position(Instant::now()),
                    start: session.start_number(),
                    content: session.content_number(),
                    plan: session.plan_number(),
                    rate,
                    tape: session.sound_tape(),
                });
            }
            session = match rest {
                Rest::Untried => {
                    // Память видеокарты освобождается не мгновенно, а общего замка ждёт и кадр.
                    drop(session);
                    rest = match self.soundtrack.tidy_up() {
                        Tidiness::Done => Rest::Sound,
                        Tidiness::CardIsBusy => Rest::Restless,
                    };
                    // Пока замок был отпущен, игру могли пустить: приказ смотрим заново.
                    self.shared.lock()
                }
                Rest::Restless => {
                    rest = Rest::Untried;
                    self.shared.wait(session, Some(REFILL_INTERVAL))
                }
                Rest::Sound => self.shared.wait(session, None),
            };
        }
    }

    fn fulfil(&mut self, order: &Order) {
        if self.content != order.content {
            self.content = order.content;
            self.soundtrack.retry_broken();
        }
        self.soundtrack.set_soft_edge(self.speakers.soft_edge());
        self.soundtrack.show(&order.timeline);
        let device = self.device.as_mut();
        let failure = device.and_then(|device| device.failure(Instant::now()));
        if self.ready_start != order.start {
            self.watch.look_after_rest(self.speakers.report());
            if let Some(loss) = failure {
                // Карта умерла до пуска. Если новая откроется, жаловаться не на что.
                journal::card_lost(loss.kind());
                self.device = None;
            }
            self.ready_start = order.start;
            self.prepare(order);
        } else if let Some(loss) = failure {
            self.lose_device(loss);
        }
        if order.is_audible() && self.device.is_none() && self.bring_card_back(order) {
            // Игра пошла с этого же места новым запуском, за ним придёт новый приказ.
            return;
        }
        if order.is_audible()
            && let Err(error) = self.refill(order)
        {
            self.lose_device(Loss::Mix(error.to_string()));
        }
        self.withdraw_complaint();
        self.tell_what_the_card_did();
        let session = self.shared.lock();
        if session.start_number() == order.start && !session.shutdown {
            drop(self.shared.wait(session, Some(REFILL_INTERVAL)));
        }
    }

    /// Готовит карту и сведение к новому запуску.
    fn prepare(&mut self, order: &Order) {
        if order.is_audible() {
            if self.device.is_none() {
                self.open_card(order.timeline.audio.sample_rate);
            }
            if let Err(loss) = self.begin(order) {
                self.lose_device(loss);
            }
        } else if let Some(device) = &mut self.device
            && !device.flush()
        {
            // Иначе карта доиграла бы остаток звука, который был до разгона.
            self.lose_device(Loss::NoAnswer);
        }
        if self.device.is_none() || !order.is_audible() {
            let mut session = self.shared.lock();
            session.sound_ready(order.start, SoundReadiness::Silent, Instant::now());
            drop(session);
            self.shared.notify();
        }
    }

    /// Открывает карту. Не вышло — говорит почему и просит вернуться к этому позже.
    fn open_card(&mut self, preferred_rate: u32) {
        self.opened_at = Some(Instant::now());
        match Device::open(self.host, preferred_rate, self.speakers) {
            Ok(device) => {
                journal::card_opened(device.format);
                self.watch.forget_clock();
                self.device = Some(device);
                self.is_card_wanted = false;
            }
            Err(error) => {
                // О пропаже говорят один раз, а открыть карту пробуют раз за разом.
                if !self.is_card_wanted {
                    journal::card_lost(WhyLost::NotOpened);
                }
                self.is_card_wanted = true;
                self.complain(error.to_string());
            }
        }
    }

    /// Пробует вернуть пропавшую карту, не останавливая игру. Отвечает, пошёл ли звук заново.
    fn bring_card_back(&mut self, order: &Order) -> bool {
        let is_rested = |opened: Instant| opened.elapsed() >= REOPEN_INTERVAL;
        if !self.is_card_wanted || !self.opened_at.is_none_or(is_rested) {
            return false;
        }
        self.open_card(order.timeline.audio.sample_rate);
        let Some(device) = &mut self.device else {
            return false;
        };
        // Новый запуск на миг останавливает картинку. Ради карты, которая открылась, но молчит,
        // она замирала бы раз за разом.
        if !device.flush() {
            self.lose_device(Loss::NoAnswer);
            return false;
        }
        let mut session = self.shared.lock();
        // Пока карту открывали, человек мог сам остановить игру или прыгнуть.
        if session.start_number() == order.start && session.phase() == PlaybackPhase::Playing {
            // Часам нужна новая карта, а дать их идущей игре нельзя: только новому запуску.
            session.play(order.rate, Instant::now());
        }
        let is_restarted = session.start_number() != order.start;
        drop(session);
        if is_restarted {
            self.speakers.count_return();
            journal::card_returned();
            self.shared.notify();
        } else {
            // Запуск ещё готовится или игру остановили: карту откроют, когда она пригодится.
            self.device = None;
            self.is_card_wanted = true;
        }
        is_restarted
    }

    /// Ставит карту и сведение на начало запуска.
    fn begin(&mut self, order: &Order) -> std::result::Result<(), Loss> {
        let Some(device) = &mut self.device else {
            return Ok(());
        };
        if !device.flush() {
            return Err(Loss::NoAnswer);
        }
        let sample_rate = device.format.sample_rate;
        let run = PlayedRun {
            start: order.start,
            first_frame: order.position.to_samples(sample_rate),
            sample_rate,
            rate: order.rate,
            frames: 0,
        };
        self.speakers.begin_run(run, device.control.clone());
        self.soundtrack
            .start(device.format, order.position, order.rate)
            .map_err(|error| Loss::Mix(error.to_string()))
    }

    /// Досыпает буфер карты доверху.
    fn refill(&mut self, order: &Order) -> Result<()> {
        let start = order.start;
        let Some(device) = &mut self.device else {
            return Ok(());
        };
        let sample_rate = f64::from(device.format.sample_rate);
        let block_lasts = Duration::from_secs_f64(BLOCK_FRAMES as f64 / sample_rate);
        while device.stock.has_room() {
            let story = BlockStory::begin(device.stock.frames());
            self.work.set(story.as_ref().and_then(|story| story.inside));
            let read = self.soundtrack.read(self.block.place());
            self.work.set(None);
            let done = story.map(BlockStory::end);
            read?;
            if let Some(tape) = &order.tape {
                let format = TapeFormat {
                    sample_rate: device.format.sample_rate,
                    channels: CHANNELS as u32,
                };
                tape.hear(self.block.heard(), order.start, format, Instant::now());
            }
            device.stock.put(&self.block);
            if self.handed != Some(order.plan) {
                journal::sound_handed(order.plan);
                self.handed = Some(order.plan);
            }
            self.watch.look(self.speakers.report(), done);
            let prefilled = device.stock.frames() as f64 >= sample_rate * PREFILL_SECONDS;
            let mut session = self.shared.lock();
            session.sound_issues.extend(self.soundtrack.take_issues());
            for (heard_at, levels) in self.soundtrack.take_levels() {
                session.record_levels(start, heard_at, levels);
            }
            if session.shutdown || session.start_number() != start {
                break;
            }
            if let Some(done) = done.filter(|_| session.phase() == PlaybackPhase::Playing) {
                done.check(block_lasts);
            }
            if prefilled && session.phase() == PlaybackPhase::Buffering {
                let ready = SoundReadiness::Device(device.control.clock.clone());
                session.sound_ready(start, ready, Instant::now());
                let playing = session.phase() == PlaybackPhase::Playing;
                device.control.set_playing(playing);
                self.shared.notify();
            }
        }
        Ok(())
    }

    /// Записывает, что карта успела насчитать с последнего куска.
    fn tell_what_the_card_did(&mut self) {
        self.watch.look(self.speakers.report(), None);
        if let Some(device) = &self.device {
            let (jumps, last) = device.control.clock.jumps();
            self.watch.look_at_clock(jumps, last);
        }
    }

    /// Остаётся без карты. Идущая игра продолжается по системным часам: часы карты без отсчётов
    /// встали бы навсегда.
    fn lose_device(&mut self, loss: Loss) {
        self.device = None;
        self.speakers.end_run();
        journal::card_lost(loss.kind());
        let (reason, is_card_wanted) = match loss {
            Loss::Card(reason) => (reason, true),
            Loss::NoAnswer => (NO_ANSWER.into(), true),
            Loss::Mix(reason) => (reason, false),
        };
        self.is_card_wanted = is_card_wanted;
        self.complain(reason);
        let mut session = self.shared.lock();
        session.continue_silently(self.ready_start, Instant::now());
        drop(session);
        self.shared.notify();
    }

    fn complain(&mut self, reason: String) {
        // Первая причина и есть настоящая: дальше карта только не открывается.
        if !self.has_complained {
            self.shared.lock().device_error = Some(reason);
            self.has_complained = true;
        }
    }

    /// Снимает жалобу, когда карта и вправду играет.
    fn withdraw_complaint(&mut self) {
        if !self.has_complained {
            return;
        }
        let run = self.speakers.report().run;
        let played = run.map(|run| f64::from(run.sample_rate).recip() * run.frames as f64);
        if played.is_some_and(|seconds| seconds >= CONFIRMATION.as_secs_f64()) {
            self.shared.lock().device_error = None;
            self.has_complained = false;
        }
    }
}
