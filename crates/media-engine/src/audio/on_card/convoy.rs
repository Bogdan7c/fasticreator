//! Общая отправка: блоки всех графов сведения едут к видеокарте вместе и с одной отметкой готовности.
//!
//! Очередь драйвера конечна, и своя отправка у каждого графа кончала её на десятке дорожек. Поэтому граф только грузит
//! блок, а уезжает погруженное один раз на кусок звука: [`Convoy::depart`] зовёт микшер, когда кусок сведён. Раньше срока
//! рейс уходит, только если ответ понадобился тут же: [`Convoy::depart_early`] и [`Convoy::wait`].
//!
//! Сколько рейсов в пути, от числа графов не зависит. На занятой видеокарте блоки не возвращаются к сроку, и дождаться
//! их некогда, а клипы вступают, опаздывают и догоняют каждый в своё время: рейс нашёлся бы на каждый кусок. Поэтому
//! досрочный рейс в пути один, а всех вместе не больше [`MOST_UNDERWAY`]. Остальное ждёт на берегу и едет следующим
//! вместе: видеокарта считает по порядку, и раньше прошлого рейса его всё равно не дождались бы.
//!
//! Друг друга графы не ждут. Опоздавший, спящий и сломанный просто ничего не грузят, отказ случается до погрузки, а
//! прогрев и догоняющие блоки уходят отдельной отправкой следом за звучащими.
use super::report;
use crate::journal::CurrentWork;
use gpu::{Draft, Gpu, GpuError, Lane, Readiness, Submission};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

/// Сколько отправок одного сведения бывает в пути: это 64 мс звука, а дольше живой блок не ждут. Не настройка: груз от
/// этого не теряется, а лишь едет вместе со следующим, и место в очереди драйвера нужно и соседним сведениям.
pub(super) const MOST_UNDERWAY: usize = 6;

/// Насколько блок нужен.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Haste {
    /// Его услышат.
    Sounding,
    /// Он восстанавливает состояние графа. Такие блоки крупные, и звучащие их дожидаться не должны.
    CatchingUp,
}

/// Чей это груз. Копии принадлежат одному графу.
#[derive(Clone, Default)]
pub(super) struct Shipper(Rc<()>);

impl PartialEq for Shipper {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Рейс, который ушёл.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Departed {
    /// Отметка, по которой видно, что видеокарта закончила.
    pub(super) mark: Submission,
    /// Когда рейс ушёл: сроки его блоков идут отсюда.
    pub(super) at: Instant,
}

#[derive(Clone, Debug)]
enum Progress {
    Loading,
    Departed(Departed),
    /// Видеокарта рейс не приняла.
    Failed(GpuError),
}

/// Один рейс. Его держат все блоки, которые на нём едут.
#[derive(Debug)]
pub(super) struct Voyage {
    progress: RefCell<Progress>,
    /// Сколько графов на нём едет.
    crew: Cell<u32>,
}

impl Voyage {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            progress: RefCell::new(Progress::Loading),
            crew: Cell::new(0),
        })
    }

    /// Сколько графов ехало этим рейсом: время в пути у них общее.
    pub(super) fn crew(&self) -> u32 {
        self.crew.get().max(1)
    }

    /// `None` — рейс ещё грузится.
    pub(super) fn departed(&self) -> gpu::Result<Option<Departed>> {
        match &*self.progress.borrow() {
            Progress::Loading => Ok(None),
            Progress::Departed(departed) => Ok(Some(*departed)),
            Progress::Failed(error) => Err(error.clone()),
        }
    }

    pub(super) fn is_loading(&self) -> bool {
        matches!(&*self.progress.borrow(), Progress::Loading)
    }

    pub(super) fn settle(&self, outcome: gpu::Result<Departed>) {
        *self.progress.borrow_mut() = match outcome {
            Ok(departed) => Progress::Departed(departed),
            Err(error) => Progress::Failed(error),
        };
    }
}

/// Сколько ждать блок.
#[derive(Clone, Copy, Debug)]
pub(super) struct Patience {
    /// Сколько времени есть у того, кто ждёт сейчас.
    pub(super) now: Duration,
    /// Сколько блоку дано с отправки. `None` — сколько угодно.
    pub(super) since_departure: Option<Duration>,
}

/// Груз одного вида для одной видеокарты.
struct Load {
    gpu: Gpu,
    haste: Haste,
    voyage: Rc<Voyage>,
    drafts: Vec<(Shipper, Draft)>,
}

/// Почему рейс уходит сейчас.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reason {
    PieceIsReady,
    /// Кусок ещё сводят, но ответ нужен уже сейчас.
    AnswerIsNeeded,
}

/// Рейс, который, насколько известно, ещё не вернулся.
struct Underway {
    gpu: Gpu,
    mark: Submission,
    reason: Reason,
    haste: Haste,
}

/// Погоня берёт только свободное время видеокарты. Опоздал звук — она замирает у всех графов сведения, и каждый раз вдвое
/// дольше: мешать соседям может любой из них. Прошла пауза, и столько же времени никто не опаздывал — счёт начинается
/// сначала.
#[derive(Clone, Copy, Debug, Default)]
struct Restraint {
    until: Option<Instant>,
    length: Duration,
}

impl Restraint {
    /// Во столько раз пауза самое большее длиннее первой: к этому времени и короткий ход становится точным сам.
    const MOST: u32 = 32;

    fn is_over(self, now: Instant) -> bool {
        self.until.is_none_or(|until| now >= until)
    }

    fn hold(&mut self, rest: Duration, now: Instant) {
        if !self.is_over(now) {
            return;
        }
        let was_calm = self.until.is_none_or(|until| now >= until + self.length);
        self.length = if was_calm {
            rest
        } else {
            (self.length * 2).min(rest * Self::MOST)
        };
        self.until = Some(now + self.length);
    }
}

struct Dock {
    lane: Lane,
    /// По порядку отправления: звучащее раньше догоняющего.
    loads: Vec<Load>,
    /// Сколько времени видеокарта займёт прогрев, который уже погружен. Едет он одним рейсом, сколько бы графов ни
    /// прогревалось.
    catching_up: Duration,
    /// Из-за погони точных ходов опаздывал сам звук.
    chasing: Restraint,
    /// По порядку отправления. Вернувшихся забывают перед новым рейсом и при уборке.
    underway: Vec<Underway>,
    /// Ради какого куска звука едет рейс. Груз в нём от разных клипов, поэтому в журнале он числится за тем, что сводят
    /// в миг отправки, а не за первым погрузившим.
    work: CurrentWork,
}

impl Dock {
    fn for_journal(&self, gpu: &Gpu) -> Gpu {
        gpu.working_for(self.work.trace())
    }

    /// Ждёт досрочные рейсы.
    fn wait_for_early(&self, deadline: Instant) -> Readiness {
        let early = |voyage: &&Underway| voyage.reason == Reason::AnswerIsNeeded;
        let are_back = self.underway.iter().filter(early).all(|voyage| {
            let left = deadline.saturating_duration_since(Instant::now());
            // С потерянной видеокарты рейс не вернётся никогда. О потере скажет сама отправка.
            let told = self.for_journal(&voyage.gpu).wait_for(voyage.mark, left);
            told.unwrap_or(Readiness::Ready) == Readiness::Ready
        });
        if are_back {
            Readiness::Ready
        } else {
            Readiness::Late
        }
    }

    /// Ждёт, пока отправку можно будет отдать не сверх меры и не застряв внутри драйвера.
    fn wait_for_room(&self, gpu: &Gpu, deadline: Instant) -> gpu::Result<Readiness> {
        let left = || deadline.saturating_duration_since(Instant::now());
        let own = self.underway.iter().filter(|known| known.gpu.is_same(gpu));
        // Столько последних рейсов в пути оставить можно, а следующий обязан вернуться.
        if let Some(in_the_way) = own.rev().nth(MOST_UNDERWAY - 1)
            && gpu.wait_for(in_the_way.mark, left())? == Readiness::Late
        {
            return Ok(Readiness::Late);
        }
        gpu.wait_for_room(self.lane, left())
    }

    /// Прогрев уехал или снят: следующему снова отдано всё время.
    fn forget_cost_of_nothing(&mut self) {
        let mut loads = self.loads.iter();
        if !loads.any(|load| load.haste == Haste::CatchingUp) {
            self.catching_up = Duration::ZERO;
        }
    }

    /// Забывает рейсы, которые вернулись, и отдаёт их память и замеры.
    fn forget_returned(&mut self) {
        self.underway.retain(|voyage| {
            // Потерянная видеокарта ничего уже не закончит, и ждать от неё нечего.
            let is_over = voyage.gpu.is_finished(voyage.mark).unwrap_or(true);
            if is_over {
                voyage.gpu.tidy_sound();
            }
            !is_over
        });
    }
}

/// Общая отправка. Копии грузят одно и то же.
#[derive(Clone)]
pub(in crate::audio) struct Convoy(Rc<RefCell<Dock>>);

impl Default for Convoy {
    fn default() -> Self {
        Self::for_work(CurrentWork::default())
    }
}

/// Чем кончилась попытка отправить погруженное.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::audio) enum Departure {
    /// Грузить снова можно с пустого места: рейс ушёл или видеокарта его не приняла, и блоки об этом знают.
    Left,
    NothingLoaded,
    /// В пути уже столько рейсов, сколько можно, или очередь драйвера полна: погруженное ждёт следующего раза.
    NoRoom,
}

/// Убрано ли за последним рейсом.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tidiness {
    Done,
    /// Видеокарта ещё считает: загляните позже.
    CardIsBusy,
}

impl Convoy {
    /// Рейсы сведения, у которого журнал пишет о работе `work`.
    pub(super) fn for_work(work: CurrentWork) -> Self {
        Self::on(Lane::Sound, work)
    }

    pub(super) fn on_lane(lane: Lane) -> Self {
        Self::on(lane, CurrentWork::default())
    }

    fn on(lane: Lane, work: CurrentWork) -> Self {
        Self(Rc::new(RefCell::new(Dock {
            lane,
            loads: Vec::new(),
            catching_up: Duration::ZERO,
            chasing: Restraint::default(),
            underway: Vec::new(),
            work,
        })))
    }

    /// Грузит блок. Отвечает, каким рейсом он поедет.
    pub(super) fn load(
        &self,
        gpu: &Gpu,
        shipper: &Shipper,
        haste: Haste,
        draft: Draft,
    ) -> Rc<Voyage> {
        let mut dock = self.0.borrow_mut();
        let is_catching_up = dock.loads.iter().any(|load| {
            let mut shippers = load.drafts.iter().map(|(shipper, _)| shipper);
            load.haste == Haste::CatchingUp && shippers.any(|loaded| loaded == shipper)
        });
        // Состояние графа идёт по порядку: обогнать собственный прогрев блоку нельзя.
        let haste = if is_catching_up {
            Haste::CatchingUp
        } else {
            haste
        };
        let is_fitting = |load: &Load| load.haste == haste && load.gpu.is_same(gpu);
        let place = dock.loads.iter().position(is_fitting).unwrap_or_else(|| {
            let place = dock.loads.partition_point(|load| load.haste <= haste);
            let load = Load {
                gpu: gpu.clone(),
                haste,
                voyage: Voyage::new(),
                drafts: Vec::new(),
            };
            dock.loads.insert(place, load);
            place
        });
        let load = &mut dock.loads[place];
        if !load.drafts.iter().any(|(loaded, _)| loaded == shipper) {
            load.voyage.crew.set(load.voyage.crew.get() + 1);
        }
        load.drafts.push((shipper.clone(), draft));
        load.voyage.clone()
    }

    /// Сколько ещё времени видеокарты можно занять прогревом. Все графы вместе занимают её не дольше `slice` подряд, а
    /// следующий рейс прогрева уходит, когда вернулся прошлый: чужой кадр в очереди успевает между ними.
    pub(super) fn room_for_catching_up(&self, slice: Duration) -> gpu::Result<Duration> {
        let dock = self.0.borrow();
        for voyage in &dock.underway {
            if voyage.haste == Haste::CatchingUp && !voyage.gpu.is_finished(voyage.mark)? {
                return Ok(Duration::ZERO);
            }
        }
        Ok(slice.saturating_sub(dock.catching_up))
    }

    /// Погружен прогрев, который займёт видеокарту на `cost`.
    pub(super) fn count_catching_up(&self, cost: Duration) {
        self.0.borrow_mut().catching_up += cost;
    }

    /// Можно ли сейчас догонять ради точности.
    pub(super) fn may_chase(&self) -> bool {
        self.0.borrow().chasing.is_over(Instant::now())
    }

    /// Звук опоздал, пока кто-то догонял: погоня замирает на `rest`, а в следующий раз дольше.
    pub(super) fn hold_chases(&self, rest: Duration) {
        self.0.borrow_mut().chasing.hold(rest, Instant::now());
    }

    /// Ждёт ли прогрев отправки, чей бы он ни был.
    pub(super) fn is_catching_up_ashore(&self) -> bool {
        let dock = self.0.borrow();
        let mut loads = dock.loads.iter();
        loads.any(|load| load.haste == Haste::CatchingUp)
    }

    /// Ждёт прогрев, который уже в пути, чей бы он ни был: без него своему нет места.
    pub(super) fn wait_for_catching_up(&self, patience: Duration) -> gpu::Result<Readiness> {
        let dock = self.0.borrow();
        let mut underway = dock.underway.iter().rev();
        let last = underway.find(|voyage| voyage.haste == Haste::CatchingUp);
        last.map_or(Ok(Readiness::Ready), |voyage| {
            dock.for_journal(&voyage.gpu)
                .wait_for(voyage.mark, patience)
        })
    }

    /// Снимает с рейса всё, что этот граф погрузил: звучание началось заново.
    pub(super) fn unload(&self, shipper: &Shipper) {
        let mut dock = self.0.borrow_mut();
        for load in &mut dock.loads {
            load.drafts.retain(|(loaded, _)| loaded != shipper);
        }
        dock.loads.retain(|load| !load.drafts.is_empty());
        dock.forget_cost_of_nothing();
    }

    /// Кусок звука сведён: погруженное уезжает. Никого не ждёт. Уехать нельзя — останется до следующего раза, и блоки,
    /// которых не дождались, посчитает эталон.
    pub(in crate::audio) fn depart(&self) -> Departure {
        self.depart_within(Duration::ZERO, Reason::PieceIsReady)
    }

    /// Отправляет погруженное посреди куска: дальше кому-то нужен ответ. Никого не ждёт.
    pub(in crate::audio) fn depart_early(&self) -> Departure {
        self.depart_within(Duration::ZERO, Reason::AnswerIsNeeded)
    }

    fn depart_within(&self, patience: Duration, reason: Reason) -> Departure {
        let deadline = Instant::now() + patience;
        let mut dock = self.0.borrow_mut();
        if dock.loads.is_empty() {
            return Departure::NothingLoaded;
        }
        if reason == Reason::AnswerIsNeeded && dock.wait_for_early(deadline) == Readiness::Late {
            return Departure::NoRoom;
        }
        dock.forget_returned();
        let mut left_behind: Vec<Load> = Vec::new();
        for load in std::mem::take(&mut dock.loads) {
            // Блоки одного графа бывают в обоих рейсах, и догоняющий не вправе уйти раньше звучащего.
            let is_blocked = left_behind.iter().any(|left| left.gpu.is_same(&load.gpu));
            let gpu = dock.for_journal(&load.gpu);
            let room = if is_blocked {
                Ok(Readiness::Late)
            } else {
                dock.wait_for_room(&gpu, deadline)
            };
            let outcome = match room {
                Ok(Readiness::Late) => {
                    left_behind.push(load);
                    continue;
                }
                Ok(Readiness::Ready) => send(&gpu, dock.lane, load.drafts),
                Err(error) => Err(error),
            };
            if let Ok(departed) = &outcome {
                dock.underway.push(Underway {
                    gpu: load.gpu,
                    mark: departed.mark,
                    reason,
                    haste: load.haste,
                });
            }
            load.voyage.settle(outcome);
        }
        dock.loads = left_behind;
        dock.forget_cost_of_nothing();
        if dock.loads.is_empty() {
            Departure::Left
        } else {
            Departure::NoRoom
        }
    }

    /// Ждёт рейс. Если он ещё грузится, сначала отправляет всё погруженное: в нём едут и чужие блоки, и им это не
    /// мешает. Ждать некогда — не отправляет: рейс уйдёт со всеми, а блок уже опоздал.
    pub(super) fn wait(
        &self,
        gpu: &Gpu,
        voyage: &Voyage,
        patience: Patience,
    ) -> gpu::Result<Readiness> {
        let deadline = Instant::now() + patience.now;
        if voyage.is_loading() && !patience.now.is_zero() {
            self.depart_within(patience.now, Reason::AnswerIsNeeded);
        }
        let Some(departed) = voyage.departed()? else {
            return Ok(Readiness::Late);
        };
        let due = patience.since_departure.map(|given| departed.at + given);
        let until = due.map_or(deadline, |due| due.min(deadline));
        gpu.wait_for(
            departed.mark,
            until.saturating_duration_since(Instant::now()),
        )
    }

    /// Отдаёт память и замеры последних рейсов: следующего, который убрал бы за ними, не будет. Никого не ждёт.
    pub(in crate::audio) fn tidy_up(&self) -> Tidiness {
        self.depart();
        let mut dock = self.0.borrow_mut();
        let is_loaded = !dock.loads.is_empty();
        dock.forget_returned();
        if is_loaded || !dock.underway.is_empty() {
            Tidiness::CardIsBusy
        } else {
            Tidiness::Done
        }
    }
}

fn send(gpu: &Gpu, lane: Lane, drafts: Vec<(Shipper, Draft)>) -> gpu::Result<Departed> {
    let mut work = match lane {
        Lane::Sound => gpu.sound_computation()?,
        Lane::Picture | Lane::Background => gpu.computation()?,
    };
    let blocks = drafts.len();
    work.add(drafts.into_iter().map(|(_, draft)| draft));
    let at = Instant::now();
    let mark = work.submit()?;
    report::departed(gpu.numbered(mark), gpu.purpose(), blocks);
    Ok(Departed { mark, at })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Опоздания подряд удлиняют паузу до предела, а спокойное время возвращает её к началу.
    #[test]
    fn a_chase_that_harms_the_sound_waits_longer_every_time() {
        const REST: Duration = Duration::from_secs(1);
        let mut restraint = Restraint::default();
        let mut now = Instant::now();
        assert!(restraint.is_over(now), "сначала догонять можно");
        for seconds in [1, 2, 4, 8, 16, 32, 32] {
            restraint.hold(REST, now);
            // Опоздания во время паузы ни при чём: никто не догоняет.
            restraint.hold(REST, now);
            let length = REST * seconds;
            assert!(!restraint.is_over(now + length - REST / 2), "{seconds}");
            now += length;
            assert!(restraint.is_over(now), "{seconds}");
        }
        now += REST * 32;
        restraint.hold(REST, now);
        assert!(restraint.is_over(now + REST), "долго было спокойно");
    }
}
