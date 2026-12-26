//! Посчитанный мир: место каждого тела на каждом шаге, удары и то, чем из этого пользуются клипы.
use super::{
    Units,
    actor::{moment_of, step_at},
    cast::{Cast, Strip, Tear},
    fasten::{Ending, turned},
    limp::{Laid, Link, Owner as Holder},
    works::Office,
};
use crate::{
    engine::plan::World,
    model::{
        ids::ClipId,
        mask::MaskVector,
        physics::{Bodies, Limp, LimpPiece, Readiness, Ride, Strike},
        time::{Time, TimeRange},
    },
};
use physics::State;
use std::{
    collections::HashMap,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// Место тела: середина и поворот.
type Pose = [f32; 3];

/// Состояние целиком запоминают раз в столько шагов: с него продолжают после правки. Чаще — больше памяти, реже —
/// дольше пересчёт; ответа это не меняет.
const KEEP_EVERY: usize = 30;

/// Мир вместе с тем, что о нём уже известно. Его держат и плеер, и расчёт.
pub(super) struct Course {
    pub(super) world: World,
    progress: Mutex<Progress>,
    advanced: Condvar,
    /// Сколько кадров прямо сейчас стоят из-за этого мира.
    waiting: AtomicUsize,
    /// Билет есть у каждого, кто на этот мир смотрит.
    ticket: Arc<()>,
}

#[derive(Default)]
pub(super) struct Progress {
    /// `None` — тела ещё не собраны.
    layout: Option<Layout>,
    pub(super) steps: Vec<Counted>,
    /// Состояние всех тел перед шагами `0`, `KEEP_EVERY`, `2 * KEEP_EVERY`…
    kept: Vec<Arc<[State]>>,
    /// Больше ничего не посчитают: всё готово или случилась беда.
    is_over: bool,
}

/// Чьи тела под какими номерами.
pub(super) struct Layout {
    pub(super) units: Units,
    /// Отпечаток тел: по нему узнают, годится ли прежний расчёт.
    pub(super) print: u64,
    pub(super) first: i64,
    pub(super) last: i64,
    owners: HashMap<ClipId, Owner>,
    links: Arc<[Link]>,
    /// Концы верёвок и пружин.
    ends: HashMap<ClipId, LinkEnds>,
}

struct Owner {
    released: Option<i64>,
    /// Тело каждой части. `None` — у части нет края.
    parts: Vec<Option<OwnBody>>,
    /// Куски из узелков.
    strips: Vec<OwnStrip>,
}

/// Кусок из узелков глазами клипа.
#[derive(Clone)]
struct OwnStrip {
    part: usize,
    /// Узелки среди всех тел и где каждый стоял, когда его отпустили.
    first: usize,
    let_go: Arc<[Pose]>,
    columns: usize,
    window: [MaskVector; 2],
    cover: Option<Arc<Laid>>,
    tears: Arc<[Tear]>,
    ends: LinkEnds,
}

/// Концы линии: за что держатся.
#[derive(Clone, Copy)]
struct LinkEnds {
    /// Чья это линия. `None` — кусок вырезан не из линии.
    link: Option<usize>,
    ends: [Hung; 2],
    /// Насколько прядь в стороне от самой линии.
    aside: MaskVector,
}

#[derive(Clone, Copy)]
enum Hung {
    Loose,
    Picture,
    /// Точка тела, отпущенного на шаге `released`. До него место знает сам клип.
    Body {
        number: usize,
        arm: [f32; 2],
        released: Option<i64>,
    },
}

/// Тело среди всех тел мира и место, где его отпустили.
#[derive(Clone, Copy)]
struct OwnBody {
    number: usize,
    let_go: Pose,
}

/// Шаг, который уже посчитан.
#[derive(Clone)]
pub(super) struct Counted {
    /// Отпечаток записи шага.
    pub(super) print: u64,
    /// Где тела стоят в конце шага.
    poses: Arc<[Pose]>,
    /// Тела, у которых порваны связи: по биту на связь.
    torn: Vec<(usize, u32)>,
    pub(super) hits: Vec<BodyHit>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BodyHit {
    pub(super) body: usize,
    pub(super) speed: f32,
    pub(super) place: [f32; 2],
}

impl Layout {
    pub(super) fn of(cast: &Cast, first: i64, last: i64) -> Self {
        let mut owners = HashMap::new();
        for (number, actor) in cast.actors.iter().enumerate() {
            let own = cast.bodies.iter().enumerate();
            let own: Vec<_> = own.filter(|(_, body)| body.actor == number).collect();
            let count = own.iter().map(|(_, body)| body.part + 1).max().unwrap_or(0);
            let mut parts = vec![None; count];
            let stands = actor.released().map(|step| actor.stands_before(step));
            for (place, body) in own {
                let stand = stands.as_ref().and_then(|stands| stands.get(body.part));
                let hold = stand.map(|stand| stand.hold(body.middle, cast.units).0);
                let hold = hold.unwrap_or_default();
                parts[body.part] = Some(OwnBody {
                    number: place,
                    let_go: [hold.place[0], hold.place[1], hold.turn],
                });
            }
            let strips = cast.strips.iter();
            let strips = strips.filter(|strip| strip.owner == Holder::Actor(number));
            let strips: Vec<_> = strips.map(|strip| OwnStrip::of(strip, cast)).collect();
            for id in actor.ids() {
                let owner = Owner {
                    released: actor.released(),
                    parts: parts.clone(),
                    strips: strips.clone(),
                };
                owners.insert(id, owner);
            }
        }
        let mut ends = HashMap::new();
        for (number, link) in cast.links.iter().enumerate() {
            let strips = cast.strips.iter();
            let strips = strips.filter(|strip| strip.owner == Holder::Rope(number));
            let strips: Vec<_> = strips.map(|strip| OwnStrip::of(strip, cast)).collect();
            let of_spring = cast
                .spring_ends
                .iter()
                .find(|(spring, _)| *spring == number);
            let of_spring = of_spring.map(|(_, ends)| LinkEnds {
                link: Some(number),
                ends: hung(*ends, cast),
                aside: MaskVector::ZERO,
            });
            // У пучка прядей концы самой линии — посередине.
            let of_rope = strips.get(strips.len() / 2).map(|strip| strip.ends);
            for id in link.ids() {
                if let Some(own) = of_rope.or(of_spring) {
                    ends.insert(id, own);
                }
                let owner = Owner {
                    released: link.is_rope().then(|| link.steps().start),
                    parts: Vec::new(),
                    strips: strips.clone(),
                };
                owners.insert(id, owner);
            }
        }
        Self {
            units: cast.units,
            print: cast.print(),
            first,
            last,
            owners,
            links: cast.links.clone(),
            ends,
        }
    }
}

fn hung(ends: [Ending; 2], cast: &Cast) -> [Hung; 2] {
    ends.map(|ending| match ending {
        Ending::Loose => Hung::Loose,
        Ending::Picture => Hung::Picture,
        Ending::Body(grasp) => {
            let actor = &cast.actors[grasp.actor()];
            // После отпускания размер у тела один и тот же: точку считают сразу с ним.
            let size = actor.released().map_or(1.0, |released| {
                let stands = actor.stands_before(released);
                let body = cast.bodies.get(grasp.body);
                let stand = body.and_then(|body| stands.get(body.part));
                stand.map_or(1.0, |stand| stand.hold([0.0; 2], cast.units).1)
            });
            Hung::Body {
                number: grasp.body,
                arm: grasp.arm.map(|side| side * size),
                released: actor.released(),
            }
        }
    })
}

impl OwnStrip {
    fn of(strip: &Strip, cast: &Cast) -> Self {
        let (hold, size, link) = match strip.owner {
            Holder::Actor(actor) => {
                let actor = &cast.actors[actor];
                let released = actor.released().unwrap_or_default();
                let (hold, size) = actor.limp_hold(released, cast.units);
                (hold, size, None)
            }
            Holder::Rope(rope) => (Default::default(), 1.0, Some(rope)),
        };
        let let_go = strip.knots.iter().map(|knot| {
            let [x, y] = turned(knot.spot.map(|side| side * size), hold.turn);
            [x + hold.place[0], y + hold.place[1], 0.0]
        });
        Self {
            part: strip.part,
            first: strip.first,
            let_go: let_go.collect(),
            columns: strip.columns,
            window: strip.window,
            cover: strip.cover.clone(),
            tears: strip.tears.as_slice().into(),
            ends: LinkEnds {
                link,
                ends: hung(strip.ends, cast),
                aside: strip.aside,
            },
        }
    }
}

/// Начало расчёта, которое переходит из прежнего мира в новый.
pub(super) struct Reusable {
    steps: Vec<Counted>,
    kept: Vec<Arc<[State]>>,
}

impl Reusable {
    /// Оставляет только то, что было до первого расхождения с записями нового мира длиной `length` шагов.
    pub(super) fn until_differs(
        mut self,
        length: usize,
        mut print_of: impl FnMut(usize) -> u64,
    ) -> Self {
        let steps = self.steps.iter().take(length).enumerate();
        let common = steps
            .take_while(|(number, step)| print_of(*number) == step.print)
            .count();
        let ready = if common == length {
            common
        } else {
            // Между запомненными состояниями продолжить не с чего: начало этого отрезка пройдут заново.
            let kept = (common / KEEP_EVERY + 1).min(self.kept.len());
            kept.saturating_sub(1) * KEEP_EVERY
        };
        self.steps.truncate(ready);
        self.kept.truncate(ready / KEEP_EVERY + 1);
        self
    }
}

impl Counted {
    /// Удар тише этого ни искрами, ни звуком не отметить: так лежащие буквы устраиваются поудобнее.
    const LEAST_HIT: f32 = 1.5;

    pub(super) fn new(print: u64, states: &[State]) -> Self {
        let poses = states.iter().map(|state| {
            let hold = state.hold();
            [hold.place[0], hold.place[1], hold.turn]
        });
        let hits = states.iter().enumerate().filter_map(|(body, state)| {
            let hit = state.hit().filter(|hit| hit.speed > Self::LEAST_HIT)?;
            Some(BodyHit {
                body,
                speed: hit.speed,
                place: hit.place,
            })
        });
        let torn = states.iter().enumerate();
        let torn = torn.filter(|(_, state)| state.torn() != 0);
        Self {
            print,
            torn: torn.map(|(body, state)| (body, state.torn())).collect(),
            poses: poses.collect(),
            hits: hits.collect(),
        }
    }
}

impl Progress {
    pub(super) fn layout(&self) -> Option<&Layout> {
        self.layout.as_ref()
    }

    /// Что уже посчитано, если тела те же самые. Сравнивать записи шагов долго, поэтому это копия: пока её
    /// разглядывают, прежний мир никого не задерживает.
    pub(super) fn reusable(&self, layout: &Layout) -> Option<Reusable> {
        let own = self.layout()?;
        let is_same = own.print == layout.print && own.first == layout.first;
        is_same.then(|| Reusable {
            steps: self.steps.clone(),
            kept: self.kept.clone(),
        })
    }

    fn take(&mut self, ready: Reusable) {
        (self.steps, self.kept) = (ready.steps, ready.kept);
    }

    /// Состояние перед ближайшим непосчитанным шагом. `None` — его не запомнили.
    pub(super) fn state(&self) -> Option<Arc<[State]>> {
        let is_kept = self.steps.len().is_multiple_of(KEEP_EVERY);
        is_kept
            .then(|| self.kept.get(self.steps.len() / KEEP_EVERY).cloned())
            .flatten()
    }

    fn add(&mut self, step: Counted, state: &[State]) {
        self.steps.push(step);
        if self.steps.len().is_multiple_of(KEEP_EVERY) {
            self.kept.push(state.into());
        }
    }

    /// Конец шага `number`; за краями посчитанного — ближайший. `None` — ни одного шага ещё нет.
    fn after(&self, number: i64) -> Option<&Counted> {
        let last = self.steps.len().checked_sub(1)?;
        let first = self.layout()?.first;
        let place = usize::try_from(number - first).unwrap_or(0).min(last);
        Some(&self.steps[place])
    }

    /// Место тела `number` в момент `at`, если на шаге `released` его отпустили из `start`.
    fn pose_at(&self, (number, start): (usize, Pose), released: i64, at: Time) -> Option<Pose> {
        let (step, part) = step_at(at);
        // Шаг `n` кончается в начале шага `n + 1`. До отпускания место известно и без расчёта.
        let place_after = |step: i64| {
            if step < released {
                return Some(start);
            }
            self.after(step)?.poses.get(number).copied()
        };
        let (before, after) = (place_after(step - 1)?, place_after(step)?);
        Some(std::array::from_fn(|side| {
            before[side] + (after[side] - before[side]) * part
        }))
    }

    fn ride(&self, owner: &Owner, body: OwnBody, at: Time) -> Option<Ride> {
        let units = self.layout()?.units;
        let start = body.let_go;
        let [x, y, turn] = self.pose_at((body.number, start), owner.released?, at)?;
        Some(Ride {
            start: units.on_frame([start[0], start[1]]),
            place: units.on_frame([x, y]),
            turn: (turn - start[2]).to_degrees(),
        })
    }

    fn limp_piece(&self, owner: &Owner, strip: &OwnStrip, at: Time) -> Option<LimpPiece> {
        let layout = self.layout()?;
        let units = layout.units;
        let released = owner.released?;
        let knots = strip.let_go.iter().enumerate();
        let knots: Option<Vec<Pose>> = knots
            .map(|(place, start)| self.pose_at((strip.first + place, *start), released, at))
            .collect();
        let mut knots = knots?;
        if let Some(cover) = &strip.cover {
            let flat: Vec<[f32; 2]> = knots.iter().map(|[x, y, _]| [*x, *y]).collect();
            let whole = cover.places(&flat).into_iter();
            knots = whole.map(|[x, y]| [x, y, 0.0]).collect();
        }
        let knots = knots.into_iter().map(|[x, y, near]| {
            let on_frame = units.on_frame([x, y]);
            [on_frame.x, on_frame.y, near * units.pixels]
        });
        let mut places: Vec<[f32; 3]> = knots.collect();
        // Там, где верёвка держится, узелка нет: её кончает само место.
        let [start, finish] = [0, 1].map(|end| self.end_place(&strip.ends, end, at));
        if let Some(start) = start {
            places.insert(0, [start.x, start.y, 0.0]);
        }
        places.extend(finish.map(|finish| [finish.x, finish.y, 0.0]));
        let (step, _) = step_at(at);
        let torn = self.after(step - 1).filter(|_| step > released);
        let torn = torn.map_or(&[][..], |counted| counted.torn.as_slice());
        let gaps = torn.iter().flat_map(|(body, bits)| {
            let own = strip.tears.iter().filter(move |tear| tear.body == *body);
            own.filter(move |tear| bits >> tear.place & 1 == 1)
                .map(|tear| tear.gap)
        });
        let mut torn: Vec<usize> = gaps.collect();
        torn.sort_unstable();
        torn.dedup();
        Some(LimpPiece {
            part: strip.part,
            columns: if strip.ends.link.is_some() {
                places.len()
            } else {
                strip.columns
            },
            window: strip.window,
            places,
            torn,
        })
    }

    /// Где в кадре то, за что держится конец линии. `None` — он ни за что не держится.
    fn end_place(&self, line: &LinkEnds, end: usize, at: Time) -> Option<MaskVector> {
        let known = || {
            let link = line.link.and_then(|link| self.layout()?.links.get(link))?;
            Some(link.end_at(end, at, line.aside))
        };
        match line.ends[end] {
            Hung::Loose => None,
            Hung::Picture => known(),
            Hung::Body {
                number,
                arm,
                released,
            } => match released.filter(|released| moment_of(*released) < at) {
                Some(released) => self.body_point(number, arm, released, at),
                None => known(),
            },
        }
    }

    fn body_point(
        &self,
        number: usize,
        arm: [f32; 2],
        released: i64,
        at: Time,
    ) -> Option<MaskVector> {
        let first = self.after(released)?.poses.get(number).copied()?;
        // На самом шаге отпускания разница меньше точки: своего места до него тело не помнит.
        let [x, y, turn] = self.pose_at((number, first), released, at)?;
        // У узелка руки нет, а третье число — глубина, а не поворот.
        let [across, down] = if arm == [0.0; 2] {
            arm
        } else {
            turned(arm, turn)
        };
        Some(self.layout()?.units.on_frame([x + across, y + down]))
    }
}

impl Course {
    pub(super) fn new(world: World) -> Self {
        Self {
            world,
            progress: Mutex::default(),
            advanced: Condvar::new(),
            waiting: AtomicUsize::new(0),
            ticket: Arc::default(),
        }
    }

    /// Стоит ли из-за этого мира чей-нибудь кадр.
    pub(super) fn holds_someone_up(&self) -> bool {
        self.waiting.load(Ordering::Relaxed) > 0
    }

    /// Смотрит ли на мир хоть кто-нибудь: плеер, экспорт или окно.
    pub(super) fn is_watched(&self) -> bool {
        Arc::strong_count(&self.ticket) > 1
    }

    /// Паника соседа готовое не портит: шаги только дописывают.
    pub(super) fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn begin(&self, layout: Layout, start: Arc<[State]>) {
        let mut progress = self.progress();
        progress.layout = Some(layout);
        progress.kept = vec![start];
    }

    pub(super) fn take(&self, ready: Reusable) {
        self.progress().take(ready);
        self.advanced.notify_all();
    }

    pub(super) fn add(&self, steps: Vec<Counted>, states: &[Vec<State>]) {
        let mut progress = self.progress();
        for (step, state) in steps.into_iter().zip(states) {
            progress.add(step, state);
        }
        self.advanced.notify_all();
    }

    /// Больше шагов не будет.
    pub(super) fn finish(&self) {
        self.progress().is_over = true;
        self.advanced.notify_all();
    }

    /// Ждёт, пока посчитают шаг, в который попадает `at`.
    fn wait_for(&self, at: Time) -> MutexGuard<'_, Progress> {
        /// Просыпаться время от времени надёжнее, чем верить, что разбудят.
        const NAP: Duration = Duration::from_millis(200);
        let mut progress = self.progress();
        let mut place = None;
        loop {
            let wanted = progress.layout().map(|layout| {
                let step = step_at(at).0 - layout.first;
                step.clamp(0, layout.last - layout.first - 1) as usize
            });
            if progress.is_over || wanted.is_some_and(|wanted| progress.steps.len() > wanted) {
                return progress;
            }
            place.get_or_insert_with(|| Queued::new(&self.waiting));
            let woken = self.advanced.wait_timeout(progress, NAP);
            progress = woken.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

/// Место в очереди за кадром: пока оно есть, расчёт занят этим миром прежде остальных.
struct Queued<'a>(&'a AtomicUsize);

impl<'a> Queued<'a> {
    fn new(waiting: &'a AtomicUsize) -> Self {
        waiting.fetch_add(1, Ordering::Relaxed);
        Self(waiting)
    }
}

impl Drop for Queued<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Терпение того, кто спрашивает.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Patience {
    /// Плеер и экспорт: без ответа кадра не будет.
    Waits,
    /// Интерфейс: ему хватит последнего, что есть.
    TakesWhatIsReady,
}

/// Тела мира глазами клипов.
pub(super) struct Fallen {
    course: Arc<Course>,
    patience: Patience,
    _ticket: Arc<()>,
    /// Пока на тела смотрят, поток расчёта не закрывают.
    office: Arc<Office>,
}

impl Fallen {
    pub(super) fn waiting(course: Arc<Course>, office: Arc<Office>) -> Self {
        Self {
            office,
            _ticket: course.ticket.clone(),
            course,
            patience: Patience::Waits,
        }
    }

    fn progress(&self, at: Time) -> MutexGuard<'_, Progress> {
        match self.patience {
            Patience::Waits => self.course.wait_for(at),
            Patience::TakesWhatIsReady => self.course.progress(),
        }
    }
}

impl Bodies for Fallen {
    fn ride_at(&self, clip: ClipId, at: Time) -> Option<Ride> {
        let progress = self.progress(at);
        let owner = progress.layout()?.owners.get(&clip)?;
        let body = owner.parts.first().copied().flatten()?;
        progress.ride(owner, body, at)
    }

    fn pieces_at(&self, clip: ClipId, at: Time) -> Option<Vec<Option<Ride>>> {
        let progress = self.progress(at);
        let owner = progress.layout()?.owners.get(&clip)?;
        let parts = owner.parts.iter();
        let rides = parts.map(|body| progress.ride(owner, (*body)?, at));
        Some(rides.collect())
    }

    fn limp_at(&self, clip: ClipId, at: Time) -> Option<Limp> {
        let progress = self.progress(at);
        let owner = progress.layout()?.owners.get(&clip)?;
        let pieces: Option<Vec<LimpPiece>> = owner
            .strips
            .iter()
            .map(|strip| progress.limp_piece(owner, strip, at))
            .collect();
        let pieces = pieces.filter(|pieces| !pieces.is_empty())?;
        Some(Limp { pieces })
    }

    fn ends_at(&self, link: ClipId, at: Time) -> [Option<MaskVector>; 2] {
        let progress = self.progress(at);
        let ends = progress.layout().and_then(|layout| layout.ends.get(&link));
        [0, 1].map(|end| {
            let ends = ends.filter(|own| matches!(own.ends[end], Hung::Body { .. }))?;
            progress.end_place(ends, end, at)
        })
    }

    fn unhurried(&self) -> Arc<dyn Bodies> {
        Arc::new(Self {
            course: self.course.clone(),
            _ticket: self.course.ticket.clone(),
            patience: Patience::TakesWhatIsReady,
            office: self.office.clone(),
        })
    }

    fn strikes_of(&self, clip: ClipId, within: TimeRange) -> Vec<Strike> {
        /// Столько шагов тело после удара молчит: отскок тут же ударил снова — это тот же удар.
        const QUIET: i64 = 6;
        let progress = self.progress(within.end());
        let Some(layout) = progress.layout() else {
            return Vec::new();
        };
        let Some(owner) = layout.owners.get(&clip) else {
            return Vec::new();
        };
        // Тело, которое упало с высоты всего кадра, ударяется так.
        let full = (2.0 * super::script::full::GRAVITY * Units::FRAME_HEIGHT).sqrt();
        // Узелки одного куска бьются почти разом: это один удар. Молчат они поэтому тоже вместе.
        let solids = owner
            .parts
            .iter()
            .flatten()
            .map(|body| body.number..body.number + 1);
        let strips = owner.strips.iter();
        let strips = strips.map(|strip| strip.first..strip.first + strip.let_go.len());
        let mut last: Vec<_> = solids.chain(strips).map(|own| (own, i64::MIN)).collect();
        // Недавний удар до начала отрезка тоже заставляет молчать.
        let first = (step_at(within.start()).0 - QUIET).max(layout.first);
        let end = step_at(within.end()).0 + 1;
        let mut strikes = Vec::new();
        for number in first..end {
            let place = usize::try_from(number - layout.first).ok();
            let Some(step) = place.and_then(|place| progress.steps.get(place)) else {
                break;
            };
            let at = moment_of(number);
            for hit in &step.hits {
                let own = last.iter_mut().find(|(own, _)| own.contains(&hit.body));
                let Some((_, before)) = own else {
                    continue;
                };
                let is_new = number.saturating_sub(*before) > QUIET;
                *before = number;
                if is_new && within.contains(at) {
                    strikes.push(Strike {
                        at,
                        place: layout.units.on_frame(hit.place),
                        force: hit.speed / full,
                    });
                }
            }
        }
        strikes
    }

    fn is_ready_until(&self, at: Time) -> bool {
        let progress = self.course.progress();
        let is_there = progress.layout().is_some_and(|layout| {
            let last = (step_at(at).0 + 1).min(layout.last);
            layout.first + progress.steps.len() as i64 >= last
        });
        progress.is_over || is_there
    }

    fn readiness(&self) -> Option<Readiness> {
        let progress = self.course.progress();
        let layout = progress.layout()?;
        let moment = |step: i64| super::actor::moment_of(step);
        let ready = layout.first + progress.steps.len() as i64;
        Some(Readiness {
            start: moment(layout.first + 1),
            ready: moment(ready),
            end: moment(layout.last),
        })
    }
}
