//! Поток расчёта: берёт миры, считает их порциями и помнит недавние, чтобы правка не начинала всё с начала.
use super::{
    cast::{Cast, Films, Troupe},
    films::{Shooting, Stock, Studio},
    script::Script,
    track::{Counted, Course, Fallen, Layout},
};
use crate::{
    engine::plan::{World, WorldMaker},
    model::{ids::ClipId, physics::Bodies},
};
use media_engine::{Gpu, playback::Wake};
use physics::{PhysicsError, Programs, Setup, Solver, State, Step};
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Столько миров помнят, даже если их уже никто не показывает: отмена правки берёт готовое. Число ограничивает только
/// память.
const REMEMBERED: usize = 8;
/// Столько длится одна отправка: видеокарта успевает и показать кадр, и посчитать физику.
const TARGET: Duration = Duration::from_millis(20);
const MOST_STEPS: usize = 60;

/// Физика всех монтажей проекта. Поток живёт, пока ответов ждёт хоть кто-нибудь: и сам владелец, и собранный монтаж.
#[derive(Clone)]
pub(crate) struct SolidsWorks(Arc<Office>);

pub(super) struct Office {
    shared: Arc<Shared>,
    /// `None` — уже закончил.
    worker: Option<JoinHandle<()>>,
}

struct Shared {
    desk: Mutex<Desk>,
    asked: Condvar,
}

#[derive(Default)]
struct Desk {
    /// Последние миры, новые — в конце.
    known: VecDeque<Arc<Course>>,
    /// Что считать; последний просят сейчас.
    queue: Vec<Order>,
    is_closed: bool,
}

struct Order {
    course: Arc<Course>,
    /// Мир, из которого можно взять начало.
    before: Option<Arc<Course>>,
}

impl SolidsWorks {
    /// `wake` просит окно перерисоваться, когда посчитано ещё немного.
    pub(crate) fn new(gpu: Gpu, wake: Wake) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            desk: Mutex::default(),
            asked: Condvar::new(),
        });
        let own = shared.clone();
        let worker = std::thread::Builder::new()
            .name("fasticut-physics".into())
            .spawn(move || own.work(&gpu, &wake))?;
        Ok(Self(Arc::new(Office {
            shared,
            worker: Some(worker),
        })))
    }

    /// Тот же расчёт для снимка монтажа.
    pub(crate) fn maker(&self, stock: Stock) -> Arc<dyn WorldMaker> {
        Arc::new(Maker {
            office: self.0.clone(),
            stock,
        })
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
}

impl WorldMaker for Maker {
    fn bodies_of(&self, mut world: World) -> Arc<dyn Bodies> {
        self.stock.dress(&mut world);
        let shared = &self.office.shared;
        let mut desk = shared.desk();
        let same = desk.known.iter().position(|known| known.world == world);
        let course = match same.and_then(|place| desk.known.remove(place)) {
            Some(course) => course,
            None => {
                let course = Arc::new(Course::new(world));
                let before = desk.known.iter().rev();
                let before = before.max_by_key(|known| known.world.shared_with(&course.world));
                let before = before.cloned();
                if desk.is_closed {
                    course.finish();
                }
                desk.queue.push(Order {
                    course: course.clone(),
                    before,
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
        let own = self.members.iter().map(|member| member.clip.id());
        own.filter(|id| other.members.iter().any(|member| member.clip.id() == *id))
            .count()
    }
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self, gpu: &Gpu, wake: &Wake) {
        let _closing = Closing(self);
        let mut running: Vec<Running> = Vec::new();
        let mut studio = Studio::default();
        let mut programs = None;
        loop {
            let next = {
                let mut desk = self.desk();
                while next_of(&running).is_none() && desk.queue.is_empty() && !desk.is_closed {
                    desk = self
                        .asked
                        .wait(desk)
                        .unwrap_or_else(PoisonError::into_inner);
                }
                if desk.is_closed {
                    running.iter().for_each(|job| job.course.finish());
                    return;
                }
                for order in std::mem::take(&mut desk.queue) {
                    running.push(Running::new(order));
                }
                // Мир, который никто уже не показывает и не помнит, считать незачем.
                running.retain(|job| Arc::strong_count(&job.course) > 1);
                next_of(&running)
            };
            let Some(next) = next else {
                studio.rest();
                continue;
            };
            let job = &mut running[next];
            match job.advance(gpu, (&mut studio, &mut programs)) {
                Ok(Pace::Goes) => {}
                Ok(Pace::Done) => {
                    job.course.finish();
                    running.remove(next);
                }
                Err(error) => {
                    // Клипы останутся там, где их отпустили: это лучше, чем плеер, который ждёт вечно.
                    eprintln!("Физика не посчиталась: {error}");
                    job.course.finish();
                    running.remove(next);
                }
            }
            if next_of(&running).is_none() {
                studio.rest();
            }
            wake();
        }
    }
}

/// Какой мир считать сейчас. Пока тянут ручку, миры сменяются быстрее кадров, и плеер стоит из-за одного из прежних:
/// его и считают первым. Потом — самый новый. Мир, который помнят на случай отмены, но никто не смотрит, ждёт.
fn next_of(running: &[Running]) -> Option<usize> {
    let urgent = running
        .iter()
        .rposition(|job| job.course.holds_someone_up());
    urgent.or_else(|| running.iter().rposition(|job| job.course.is_watched()))
}

/// Поток кончился сам или упал: ждать его больше некому.
struct Closing<'a>(&'a Shared);

impl Drop for Closing<'_> {
    fn drop(&mut self) {
        let mut desk = self.0.desk();
        desk.is_closed = true;
        desk.known.iter().for_each(|course| course.finish());
        desk.queue.iter().for_each(|order| order.course.finish());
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
    stage: Stage,
    /// Сколько шагов отправлять за раз: зависит от того, сколько заняли прошлые.
    batch: usize,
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
    state: Arc<[State]>,
    done: usize,
}

impl Running {
    fn new(order: Order) -> Self {
        Self {
            course: order.course,
            before: order.before,
            stage: Stage::New,
            batch: 4,
        }
    }

    fn advance(
        &mut self,
        gpu: &Gpu,
        (studio, programs): (&mut Studio, &mut Option<Programs>),
    ) -> Result<Pace, PhysicsError> {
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
                    let film = studio
                        .known(shooting)
                        .or_else(|| studio.shoot(gpu, shooting));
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

    /// Проходит ещё несколько шагов.
    fn count(&mut self, gpu: &Gpu) -> Result<Pace, PhysicsError> {
        let Stage::Counting(ready) = &mut self.stage else {
            return Ok(Pace::Done);
        };
        let script = Script::of(&self.course.world, &ready.cast, ready.span);
        let left = (script.last - script.first) as usize - ready.done;
        if left == 0 {
            return Ok(Pace::Done);
        }
        let numbers = ready.done..ready.done + left.min(self.batch);
        let steps: Vec<Step> = numbers
            .map(|number| script.step(script.first + number as i64))
            .collect();
        let started = Instant::now();
        let states = ready.solver.run(&ready.state, &steps)?.read(gpu)?;
        let spent = started.elapsed().as_secs_f64() / steps.len() as f64;
        self.batch = ((TARGET.as_secs_f64() / spent) as usize).clamp(1, MOST_STEPS);
        let counted = steps.iter().zip(&states);
        let counted = counted.map(|(step, states)| Counted::new(step.print(), states));
        self.course.add(counted.collect(), &states);
        ready.done += steps.len();
        if let Some(last) = states.last() {
            ready.state = last.as_slice().into();
        }
        Ok(Pace::Goes)
    }

    /// Собирает тела и берёт готовое начало из прежнего мира. `None` — считать нечего.
    fn assemble(
        &mut self,
        (gpu, programs): (&Gpu, &mut Option<Programs>),
        cast: Cast,
        span: (i64, i64),
    ) -> Result<Option<Ready>, PhysicsError> {
        let script = Script::of(&self.course.world, &cast, span);
        if cast.count() == 0 {
            return Ok(None);
        }
        let (first, last) = (script.first, script.last);
        let start: Arc<[State]> = vec![State::default(); cast.count()].into();
        let layout = Layout::of(&cast, first, last);
        let ready = self
            .before
            .take()
            .and_then(|before| before.progress().reusable(&layout));
        let print_of = |number: usize| script.step(first + number as i64).print();
        let ready = ready.map(|ready| ready.until_differs((last - first) as usize, print_of));
        self.course.begin(layout, start.clone());
        if let Some(ready) = ready {
            self.course.take(ready);
        }
        let progress = self.course.progress();
        let done = progress.steps.len();
        let state = progress.state();
        drop(progress);
        if done == (last - first) as usize {
            return Ok(None);
        }
        let programs = match programs {
            Some(ready) => ready,
            None => programs.insert(Programs::build(gpu)?),
        };
        let solver = Solver::new(
            programs,
            &Setup {
                forms: &cast.forms,
                bodies: &cast.for_solver(),
                strangers: &cast.strangers(),
                ties: &cast.ties,
                pieces: &cast.pieces(),
            },
        )?;
        Ok(Some(Ready {
            span,
            cast,
            solver,
            state: state.unwrap_or(start),
            done,
        }))
    }
}
