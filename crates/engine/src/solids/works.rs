//! Поток расчёта: берёт миры, считает их порциями и помнит недавние, чтобы правка не начинала всё с начала.
use super::{
    answers::answer_all,
    basis,
    cast::{Cast, Films, Troupe},
    failure::{self, WorkError},
    films::{Shooting, Stock, Studio},
    keeping::Keeping,
    recording::KeepFailure,
    rig::Layout,
    script::Script,
    shelf::KeptShelf,
    stage::Fallen,
    track::{Course, REEL_STEPS},
};
use crate::{
    journal::{self, Counting, Sought, Store, WorldIs},
    model::{ids::ClipId, physics::Bodies},
    plan::{World, WorldMaker, track::PlaybackClip},
};
use media_engine::{Gpu, playback::Wake, render::Glance};
use physics::{PhysicsError, Programs, Reel, Setup, Solver, Step};
use std::{
    collections::{HashSet, VecDeque},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak},
    thread::JoinHandle,
    time::{Duration, Instant},
};
use trace::Causes;

/// Столько миров помнят, даже если их уже никто не показывает: отмена правки берёт готовое. Число ограничивает только
/// память.
const REMEMBERED: usize = 8;
/// Столько длится одна отправка: видеокарта успевает и показать кадр, и посчитать физику.
const TARGET: Duration = Duration::from_millis(20);
const MOST_STEPS: usize = 60;
/// Столько видеопамяти занимают ленты всех миров вместе: это восемь минут падения тысячи предметов. Это защита памяти, а
/// не вкус: ответ от неё не меняется, выброшенное считают снова.
const ROOM: u64 = 512 * 1024 * 1024;

/// Физика всех монтажей проекта. Поток живёт, пока ответов ждёт хоть кто-нибудь: и сам владелец, и собранный монтаж.
#[derive(Clone)]
pub struct SolidsWorks(Arc<Office>);

pub(super) struct Office {
    shared: Arc<Shared>,
    /// `None` — уже закончил.
    worker: Option<JoinHandle<()>>,
}

struct Shared {
    /// Сколько байтов отдано лентам всех миров.
    room: u64,
    desk: Mutex<Desk>,
    asked: Condvar,
}

#[derive(Default)]
struct Desk {
    /// Последние миры, новые — в конце.
    known: VecDeque<Arc<Course>>,
    /// Что считать; последний просят сейчас.
    queue: Vec<Order>,
    /// Миры, о телах которых спросило окно.
    curious: Vec<Arc<Course>>,
    /// Что записать на диск.
    keeping: VecDeque<Keeping>,
    is_closed: bool,
    /// Видеокарта нужна другим: дальше пока не считают.
    is_held: bool,
    /// Поток упал, и вот номер этого сбоя: считать больше некому.
    crashed: Option<u64>,
}

struct Order {
    course: Arc<Course>,
    asked: Instant,
    /// Мир, из которого можно взять начало.
    before: Option<Arc<Course>>,
    /// Где искать файл, в котором всё уже посчитано.
    shelf: KeptShelf,
    causes: Causes,
}

impl SolidsWorks {
    /// `wake` просит окно перерисоваться, когда посчитано ещё немного.
    pub fn new(gpu: Gpu, wake: Wake) -> std::io::Result<Self> {
        Self::within(ROOM, gpu, wake)
    }

    pub(super) fn within(room: u64, gpu: Gpu, wake: Wake) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            room,
            desk: Mutex::default(),
            asked: Condvar::new(),
        });
        let own = shared.clone();
        let worker = std::thread::Builder::new()
            .name("fasticreator-physics".into())
            .spawn(move || own.work(&gpu, &wake))?;
        Ok(Self(Arc::new(Office {
            shared,
            worker: Some(worker),
        })))
    }

    /// Сколько кусков ленты лежит в видеопамяти у всех миров вместе.
    #[cfg(test)]
    pub(super) fn reels(&self) -> usize {
        let desk = self.0.shared.desk();
        desk.known.iter().map(|own| own.progress().reels()).sum()
    }

    pub(super) fn office(&self) -> Arc<Office> {
        self.0.clone()
    }

    pub(crate) fn valve(&self) -> Valve {
        Valve(Arc::downgrade(&self.0.shared))
    }

    /// Тот же расчёт для снимка монтажа.
    pub fn maker(&self, stock: Stock) -> Arc<dyn WorldMaker> {
        self.maker_because(stock, Causes::UNKNOWN)
    }

    /// То же, но журнал узнает, из-за чего мир понадобился.
    pub fn maker_because(&self, stock: Stock, causes: Causes) -> Arc<dyn WorldMaker> {
        Arc::new(Maker {
            office: self.0.clone(),
            stock,
            causes,
        })
    }
}

/// Кран у расчёта. Самого расчёта он в живых не держит.
pub(crate) struct Valve(Weak<Shared>);

impl Valve {
    /// Закрыт — начатая порция шагов дойдёт до конца, и видеокарта свободна. Посчитанное остаётся, и открытый он продолжит с того же места.
    pub(crate) fn hold(&self, is_held: bool) {
        if let Some(shared) = self.0.upgrade() {
            shared.desk().is_held = is_held;
            shared.asked.notify_all();
        }
    }
}

impl Office {
    /// Просят записать мир в файл.
    pub(super) fn keep(&self, keeping: Keeping) {
        let mut desk = self.shared.desk();
        if desk.crashed.is_some() || desk.is_closed {
            drop(desk);
            keeping.end(KeepFailure::Gone);
            return;
        }
        desk.keeping.push_back(keeping);
        self.shared.asked.notify_all();
    }

    /// О записи сказали новое.
    pub(super) fn nudge(&self) {
        self.shared.nudge();
    }

    /// То же для чужого потока. Самого расчёта он в живых не держит.
    pub(super) fn wakes(&self) -> Wake {
        let shared = Arc::downgrade(&self.shared);
        Arc::new(move || {
            if let Some(shared) = shared.upgrade() {
                shared.nudge();
            }
        })
    }

    /// О телах этого мира спросили.
    pub(super) fn wonder(&self, course: &Arc<Course>) {
        let mut desk = self.shared.desk();
        if !desk.curious.iter().any(|known| Arc::ptr_eq(known, course)) {
            desk.curious.push(course.clone());
        }
        self.shared.asked.notify_all();
    }
}

impl Drop for Office {
    fn drop(&mut self) {
        self.shared.desk().is_closed = true;
        self.shared.asked.notify_all();
        // Видеокарту нельзя закрывать под ногами у расчёта, а начатая порция коротка.
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            eprintln!("Поток физики упал");
        }
    }
}

struct Maker {
    office: Arc<Office>,
    stock: Stock,
    causes: Causes,
}

impl WorldMaker for Maker {
    fn bodies_of(&self, mut world: World) -> Arc<dyn Bodies> {
        self.stock.dress(&mut world);
        self.stock.shelves.physics.dress(&mut world);
        let shared = &self.office.shared;
        let mut desk = shared.desk();
        let same = desk.known.iter().position(|known| known.world == world);
        let course = match same.and_then(|place| desk.known.remove(place)) {
            Some(course) => {
                basis::note_same_world(&self.causes);
                journal::looked(Store::World, Sought::Found);
                course
            }
            None => {
                journal::looked(Store::World, Sought::Missed);
                let course = Arc::new(Course::new(world));
                // Из равных `max_by_key` отдаёт последний, а нужен самый свежий мир: старые от нынешнего отличаются больше.
                let before = desk.known.iter();
                let before = before.max_by_key(|known| known.world.shared_with(&course.world));
                let before = before.cloned();
                if let Some(number) = desk.crashed {
                    course.give_up(number);
                }
                if desk.is_closed {
                    course.finish();
                }
                desk.queue.push(Order {
                    course: course.clone(),
                    asked: Instant::now(),
                    before,
                    shelf: self.stock.shelves.physics.clone(),
                    causes: self.causes,
                });
                course
            }
        };
        if desk.known.len() >= REMEMBERED {
            desk.known.pop_front();
        }
        desk.known.push_back(course.clone());
        let fallen = Fallen::waiting(course, self.office.clone());
        // Мир могли бросить на полпути, а теперь на него снова смотрят.
        shared.asked.notify_all();
        Arc::new(fallen)
    }
}

impl World {
    /// Сколько тел у двух миров одни и те же: у правленого мира их больше всего с ним самим до правки.
    fn shared_with(&self, other: &Self) -> usize {
        let ids = |world: &Self| -> HashSet<ClipId> {
            let bodies = world.members.iter().map(|member| member.clip.id());
            let matters = world.matters.iter().map(PlaybackClip::id);
            let rippled = world.rippled.iter().map(PlaybackClip::id);
            bodies.chain(matters).chain(rippled).collect()
        };
        ids(self).intersection(&ids(other)).count()
    }
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Будит поток. Замок берут, чтобы звонок не пришёлся на миг между его взглядом на дела и сном.
    fn nudge(&self) {
        drop(self.desk());
        self.asked.notify_all();
    }

    fn work(&self, gpu: &Gpu, wake: &Wake) {
        let mut closing = Closing {
            shared: self,
            running: Vec::new(),
            keeping: VecDeque::new(),
        };
        let Closing {
            running, keeping, ..
        } = &mut closing;
        let mut studio = Studio::default();
        let mut programs = None;
        let mut glance = None;
        loop {
            let (next, curious) = {
                let mut desk = self.desk();
                loop {
                    keeping.append(&mut desk.keeping);
                    keeping.iter_mut().for_each(Keeping::heed);
                    let has_file_work = keeping.front().is_some_and(Keeping::has_work);
                    if desk.is_closed
                        || has_file_work
                        || everyone(&desk, running, keeping).any(|course| course.plays_rejected())
                        || !desk.queue.is_empty()
                        || !desk.curious.is_empty()
                        || (!desk.is_held && next_of(running).is_some())
                    {
                        break;
                    }
                    let woken = self.asked.wait(desk);
                    desk = woken.unwrap_or_else(PoisonError::into_inner);
                }
                if desk.is_closed {
                    for order in keeping.drain(..) {
                        order.end(KeepFailure::Gone);
                    }
                    running.iter().for_each(|job| job.course.finish());
                    return;
                }
                for order in std::mem::take(&mut desk.queue) {
                    running.push(Running::new(order));
                }
                let let_down = everyone(&desk, running, keeping);
                let let_down: Vec<_> = let_down
                    .filter(|course| course.plays_rejected())
                    .cloned()
                    .collect();
                if !let_down.is_empty() {
                    // Прежде всего остального: иначе с негодной лентой успели бы и показать кадр, и записать файл.
                    drop(desk);
                    for course in let_down.iter().filter(|course| course.lose_kept()) {
                        count_again(course, running);
                    }
                    wake();
                    continue;
                }
                // Мир, который никто уже не показывает и не помнит, считать незачем.
                running.retain(|job| {
                    Arc::strong_count(&job.course) > 1 && (!job.is_done || job.course.is_watched())
                });
                let next = next_of(running).filter(|_| !desk.is_held);
                (next, std::mem::take(&mut desk.curious))
            };
            // Ответ короткий, а рука ждёт его прямо сейчас: сначала он.
            bring_back(&curious, running, gpu);
            if let Some(order) = keeping.front_mut()
                && order.advance(gpu, |course| {
                    bring_back(std::slice::from_ref(course), running, gpu);
                })
            {
                keeping.pop_front();
            }
            if tell(&curious, gpu, &mut glance) {
                wake();
            }
            // Вернувшееся тоже занимает место, а ответ уже отдан.
            self.tidy();
            let Some(next) = next else {
                studio.rest();
                continue;
            };
            let job = &mut running[next];
            let course = job.course.clone();
            let outcome = failure::staged(&course);
            match outcome.and_then(|()| job.advance(gpu, (&mut studio, &mut programs))) {
                Ok(Pace::Goes) => {}
                Ok(Pace::Done) => {
                    job.course.finish();
                    job.tell(None);
                    // Собранные тела ещё пригодятся: по ним возвращают выброшенные куски ленты.
                    job.is_done = true;
                }
                Err(error) => {
                    // Клипы останутся там, где их застал отказ: это лучше, чем плеер, который ждёт вечно.
                    job.tell(Some(WorldIs::Failed));
                    failure::settle(&job.course, &error, &job.causes);
                    job.course.finish();
                    running.remove(next);
                }
            }
            self.tidy();
            keeping.iter().for_each(Keeping::tell);
            // Вопрос мог ждать как раз этих шагов.
            if tell(&[course], gpu, &mut glance) {
                wake();
            }
            if next_of(running).is_none() {
                studio.rest();
            }
            wake();
        }
    }
}

impl Shared {
    /// Следит, чтобы ленты не заняли лишнего. Первыми страдают миры, на которые никто не смотрит.
    fn tidy(&self) {
        let known: Vec<_> = self.desk().known.iter().cloned().collect();
        let sizes = known.iter().map(|course| course.progress().bytes());
        let mut extra = sizes.sum::<u64>().saturating_sub(self.room);
        let (watched, idle): (Vec<_>, Vec<_>) =
            known.into_iter().partition(|course| course.is_watched());
        for course in idle.iter().chain(&watched) {
            if extra == 0 {
                return;
            }
            let mut progress = course.progress();
            let before = progress.bytes();
            progress.shrink(before.saturating_sub(extra));
            extra = extra.saturating_sub(before - progress.bytes());
        }
    }
}

/// Все миры, о которых поток знает. Один и тот же бывает здесь не раз.
fn everyone<'a>(
    desk: &'a Desk,
    running: &'a [Running],
    keeping: &'a VecDeque<Keeping>,
) -> impl Iterator<Item = &'a Arc<Course>> {
    let running = running.iter().map(|job| &job.course);
    let keeping = keeping.iter().map(Keeping::course);
    desk.known.iter().chain(running).chain(keeping)
}

/// Считает мир заново, с первого шага.
fn count_again(course: &Arc<Course>, running: &mut Vec<Running>) {
    let job = running.iter_mut();
    let job = job.into_iter().find(|job| Arc::ptr_eq(&job.course, course));
    match job {
        Some(job) => job.start_over(),
        None => running.push(Running::again(course, None)),
    }
}

/// Считает заново выброшенные куски ленты, без которых не ответить: и те, что ждёт кадр, и те, о которых спросило окно.
fn bring_back(curious: &[Arc<Course>], running: &mut Vec<Running>, gpu: &Gpu) {
    for course in curious {
        course.want(&course.answers.asked_moments());
        if read_back(course, gpu) {
            // Файл пропал, пока монтаж был открыт: считаем то, что в нём лежало.
            count_again(course, running);
        } else if course.next_wanted().is_some()
            && !running.iter().any(|job| Arc::ptr_eq(&job.course, course))
        {
            // Мир давно посчитан, и тела разобрали. Соберут их снова, а всё готовое он возьмёт у самого себя.
            running.push(Running::again(course, Some(course.clone())));
        }
    }
    for job in running {
        if read_back(&job.course, gpu) {
            job.start_over();
        }
        if job.course.next_wanted().is_none() {
            continue;
        }
        if let Err(error) = job.bring_back(gpu) {
            failure::settle(&job.course, &error, &job.causes);
        }
    }
}

/// Возвращает с диска куски, которых ждут. `true` — файла больше нет, и расчёт начат заново.
fn read_back(course: &Course, gpu: &Gpu) -> bool {
    while let Some(number) = course.next_wanted() {
        let kept = course.progress().kept().cloned();
        let Some(kept) = kept else {
            return false;
        };
        match kept.reel(gpu, number) {
            Ok(reel) => course.restore(number, reel),
            Err(error) => {
                eprintln!("Закреплённая физика не прочиталась: {error}");
                return course.lose_kept();
            }
        }
    }
    false
}

/// Отвечает окну. `true` — есть что показать.
fn tell(curious: &[Arc<Course>], gpu: &Gpu, glance: &mut Option<Glance>) -> bool {
    let mut has_told = false;
    for course in curious {
        match answer_all(course, gpu, glance) {
            Ok(told) => has_told |= told,
            Err(error) => eprintln!("Физика не ответила окну: {error}"),
        }
    }
    has_told
}

/// Какой мир считать сейчас. Пока тянут ручку, миры сменяются быстрее кадров, и плеер стоит из-за одного из прежних:
/// его и считают первым. Потом — самый новый. Мир, который помнят на случай отмены, но никто не смотрит, ждёт.
fn next_of(running: &[Running]) -> Option<usize> {
    let left = |job: &Running| !job.is_done;
    let urgent = running
        .iter()
        .rposition(|job| left(job) && job.course.holds_someone_up());
    urgent.or_else(|| {
        running
            .iter()
            .rposition(|job| left(job) && job.course.is_watched())
    })
}

/// Работа потока. Кончился он сам или упал — ждать его больше некому, и сказать об этом надо всем, кто ждёт.
struct Closing<'a> {
    shared: &'a Shared,
    running: Vec<Running>,
    /// Что записывают на диск.
    keeping: VecDeque<Keeping>,
}

impl Drop for Closing<'_> {
    fn drop(&mut self) {
        let mut desk = self.shared.desk();
        desk.is_closed = true;
        if std::thread::panicking() {
            // Досчитанному верить можно и дальше: чего в нём нет, видно по ленте.
            let busy = self.running.iter().find(|job| !job.is_done);
            desk.crashed = Some(failure::crashed(
                busy.map(|job| (&*job.course, &job.causes)),
            ));
        }
        let running = self.running.iter().map(|job| &job.course);
        let queue = desk.queue.iter().map(|order| &order.course);
        for course in running.chain(queue).chain(&desk.known) {
            if let Some(number) = desk.crashed {
                course.give_up(number);
            }
            course.finish();
        }
        let orders = self.keeping.drain(..);
        for order in orders.chain(std::mem::take(&mut desk.keeping)) {
            order.end(KeepFailure::Gone);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pace {
    Goes,
    Done,
}

/// Мир, который сейчас считают.
struct Running {
    course: Arc<Course>,
    before: Option<Arc<Course>>,
    shelf: KeptShelf,
    /// Из-за чего мир понадобился: версия документа.
    causes: Causes,
    stage: Stage,
    /// Сколько шагов отправлять за раз: зависит от того, сколько заняли прошлые.
    batch: usize,
    is_done: bool,
    /// Что об этом расчёте узнает журнал. `None` — уже рассказано.
    story: Option<Counting>,
    /// Сколько первых шагов не пришлось считать: они взяты у прежнего мира.
    reused: usize,
    /// Всё посчитанное лежало на диске.
    is_read: bool,
}

/// До чего дошла работа.
enum Stage {
    New,
    /// Снимают силуэты тех, чью форму видно только на картинке.
    Filming {
        troupe: Box<Troupe>,
        /// Последний снимают сейчас.
        left: Vec<(ClipId, Shooting)>,
        films: Films,
    },
    Counting(Box<Ready>),
}

/// Собранные тела и то, на чём остановились.
struct Ready {
    span: (i64, i64),
    cast: Cast,
    solver: Solver,
    /// Кусок ленты, который сейчас заполняют.
    reel: Option<Reel>,
    done: usize,
}

impl Running {
    fn new(order: Order) -> Self {
        Self {
            course: order.course,
            before: order.before,
            shelf: order.shelf,
            causes: order.causes,
            stage: Stage::New,
            batch: 4,
            is_done: false,
            story: Some(journal::counting(order.asked.elapsed())),
            reused: 0,
            is_read: false,
        }
    }

    /// Мир, который уже считали. `before` — откуда взять готовое.
    fn again(course: &Arc<Course>, before: Option<Arc<Course>>) -> Self {
        Self::new(Order {
            course: course.clone(),
            asked: Instant::now(),
            before,
            shelf: KeptShelf::default(),
            causes: Causes::UNKNOWN,
        })
    }

    /// Считать придётся с первого шага: прежнее пропало. В файлах больше не ищут: тот, что не прочитался, нашёлся бы снова.
    fn start_over(&mut self) {
        self.shelf = KeptShelf::default();
        self.is_done = false;
        self.is_read = false;
        self.reused = 0;
        self.story = Some(journal::counting(Duration::ZERO));
        self.before = None;
        self.stage = Stage::New;
    }

    /// Рассказывает журналу, чем кончился расчёт. `None` — сам досчитал до конца или прочёл готовое.
    fn tell(&mut self, trouble: Option<WorldIs>) {
        let usual = if self.is_read {
            WorldIs::Read
        } else {
            WorldIs::Counted
        };
        if let Some(story) = self.story.take() {
            let steps = self.course.progress().steps().len();
            story.is_over(steps, self.reused, trouble.unwrap_or(usual));
        }
    }

    fn advance(
        &mut self,
        gpu: &Gpu,
        (studio, programs): (&mut Studio, &mut Option<Programs>),
    ) -> Result<Pace, WorkError> {
        match &mut self.stage {
            Stage::New => {
                let Some(troupe) = Troupe::of(&self.course.world) else {
                    return Ok(Pace::Done);
                };
                self.stage = Stage::Filming {
                    left: troupe.shootings(),
                    films: Films::new(),
                    troupe: Box::new(troupe),
                };
                Ok(Pace::Goes)
            }
            Stage::Filming { left, films, .. } => {
                let started = Instant::now();
                while let Some((clip, shooting)) = left.last_mut() {
                    let film = match studio.known(shooting) {
                        Some(film) => Some(film),
                        None => studio.shoot(gpu, shooting)?,
                    };
                    if let Some(film) = film {
                        films.insert(*clip, film);
                        left.pop();
                    }
                    if started.elapsed() > TARGET {
                        break;
                    }
                }
                if !left.is_empty() {
                    return Ok(Pace::Goes);
                }
                let Stage::Filming { troupe, films, .. } =
                    std::mem::replace(&mut self.stage, Stage::New)
                else {
                    return Ok(Pace::Done);
                };
                let span = troupe.span;
                let Some(ready) = self.assemble((gpu, programs), troupe.into_cast(&films), span)?
                else {
                    return Ok(Pace::Done);
                };
                self.stage = Stage::Counting(Box::new(ready));
                Ok(Pace::Goes)
            }
            Stage::Counting(_) => self.count(gpu),
        }
    }

    /// Проходит ещё несколько шагов. Состояние тел остаётся на карте: отсюда уходят записи шагов, а приходят удары.
    fn count(&mut self, gpu: &Gpu) -> Result<Pace, WorkError> {
        let Stage::Counting(ready) = &mut self.stage else {
            return Ok(Pace::Done);
        };
        let script = Script::of(&self.course.world, &ready.cast, ready.span);
        let left = (script.last - script.first) as usize - ready.done;
        if left == 0 {
            return Ok(Pace::Done);
        }
        let place = ready.done % REEL_STEPS;
        let reel = match ready.reel.take().filter(|_| place > 0) {
            Some(reel) => reel,
            None => {
                let reel = reel_for(gpu, &ready.cast, left.min(REEL_STEPS))?;
                self.course.add_reel(reel.clone());
                reel
            }
        };
        // Порция не переходит через край куска: на нём снимают состояние.
        let count = left.min(self.batch).min(REEL_STEPS - place);
        let numbers = ready.done..ready.done + count;
        let steps: Vec<Step> = numbers
            .map(|number| script.step(script.first + number as i64))
            .collect();
        let news = timed(&mut self.batch, &steps, || {
            ready.solver.run(&steps, &reel, place)?.wait(gpu)
        })?;
        ready.done += count;
        let is_reel_over = ready.done.is_multiple_of(REEL_STEPS);
        let kept = is_reel_over.then(|| ready.solver.keep()).transpose()?;
        self.course
            .add(steps.iter().map(Step::print).zip(news), kept);
        ready.reel = Some(reel);
        Ok(Pace::Goes)
    }

    /// Проходит выброшенные куски ленты ещё раз, со снимка перед каждым. Там, где расчёт остановился, он потом и продолжит.
    fn bring_back(&mut self, gpu: &Gpu) -> Result<(), WorkError> {
        // Тела ещё собирают: кусок вернут, как только соберут.
        let Stage::Counting(ready) = &mut self.stage else {
            return Ok(());
        };
        let script = Script::of(&self.course.world, &ready.cast, ready.span);
        let whole = (script.last - script.first) as usize;
        let here = ready.solver.keep()?;
        let mut steps_again = 0;
        while let Some(number) = self.course.next_wanted() {
            let first = number * REEL_STEPS;
            let length = (whole - first).min(REEL_STEPS);
            let reel = reel_for(gpu, &ready.cast, length)?;
            let start = self.course.progress().start_of(number);
            ready.solver.rewind(start);
            let mut place = 0;
            while place < length {
                let count = (length - place).min(self.batch);
                let numbers = first + place..first + place + count;
                let steps: Vec<Step> = numbers
                    .map(|number| script.step(script.first + number as i64))
                    .collect();
                // Удары и отпечатки этих шагов уже известны.
                timed(&mut self.batch, &steps, || {
                    ready.solver.run(&steps, &reel, place)?.wait(gpu)
                })?;
                place += count;
            }
            self.course.restore(number, reel);
            steps_again += length;
        }
        if steps_again > 0 {
            journal::brought_back(steps_again);
        }
        ready.solver.rewind(Some(here));
        Ok(())
    }

    /// Собирает тела и берёт готовое начало из прежнего мира. `None` — считать нечего.
    fn assemble(
        &mut self,
        (gpu, programs): (&Gpu, &mut Option<Programs>),
        cast: Cast,
        span: (i64, i64),
    ) -> Result<Option<Ready>, WorkError> {
        let script = Script::of(&self.course.world, &cast, span);
        if cast.count() == 0 && cast.basin.is_none() && cast.air.is_none() && cast.pond.is_none() {
            return Ok(None);
        }
        let (first, last) = (script.first, script.last);
        let layout = Arc::new(Layout::of(gpu, &cast, (first, last))?);
        let print_of = |number: usize| script.step(first + number as i64).print();
        if let Some(kept) = self.shelf.find(&self.course.world, &layout, print_of) {
            basis::settle_read(&self.course, &layout, &self.causes);
            self.course.begin_read(layout, kept);
            self.is_read = true;
            return Ok(None);
        }
        let before = self.before.take();
        let ready = before
            .as_ref()
            .and_then(|before| before.progress().reusable(&layout));
        let ready = ready.map(|ready| ready.until_differs((last - first) as usize, print_of));
        let worlds = (&*self.course, before.as_deref());
        basis::settle(worlds, &layout, ready.as_ref(), &self.causes);
        self.course.begin(layout, ready);
        let (done, start) = {
            let progress = self.course.progress();
            (progress.steps().len(), progress.start())
        };
        self.reused = done;
        let programs = match programs {
            Some(ready) => ready,
            None => programs.insert(Programs::build(gpu)?),
        };
        let mut solver = Solver::new(
            programs,
            &Setup {
                forms: &cast.forms,
                bodies: &cast.for_solver(),
                strangers: &cast.strangers(),
                ties: &cast.ties,
                pieces: &cast.pieces(),
                brittle: &cast.brittle,
                basin: cast.basin.clone(),
                air: cast.air.clone(),
                pond: cast.pond.clone(),
            },
        )?;
        solver.rewind(start);
        Ok(Some(Ready {
            span,
            cast,
            solver,
            reel: None,
            done,
        }))
    }
}

/// Чистый кусок ленты под все тела мира его вещество, дым и рябь.
fn reel_for(gpu: &Gpu, cast: &Cast, steps: usize) -> Result<Reel, PhysicsError> {
    cast.shape(steps).reel(gpu)
}

/// Делает работу и подбирает, сколько шагов отправить в следующий раз.
fn timed<T>(
    batch: &mut usize,
    steps: &[Step],
    work: impl FnOnce() -> Result<T, PhysicsError>,
) -> Result<T, PhysicsError> {
    let started = Instant::now();
    let done = work()?;
    let spent = started.elapsed().as_secs_f64() / steps.len() as f64;
    *batch = ((TARGET.as_secs_f64() / spent) as usize).clamp(1, MOST_STEPS);
    Ok(done)
}
