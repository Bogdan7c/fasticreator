//! Посчитанный мир: лента с местами тел в видеопамяти и то немногое, что о ней знает процессор, — отпечатки, скорость и
//! удары. Самих мест здесь нет: рисование получает номера шагов и читает ленту на карте.
use super::stage::{Bring, Track};
use super::{
    actor::{moment_of, step_at},
    answers::Answers,
    gas::PuffView,
    kept::KeptTape,
    matter::PourView,
    rig::{Layout, Owner},
};
use crate::{
    model::{physics::Basis, time::Time},
    plan::World,
};
use media_engine::timeline::{
    BodyRecords, BodyUnits, GasFlow, MatterFlow, Posture, TapePiece, WaveFlow,
};
use physics::{Air, Knock, News, Reel, Snapshot};
use std::{
    collections::BTreeSet,
    hash::{DefaultHasher, Hash, Hasher},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// Шагов в одном куске ленты. Перед каждым куском лежит снимок состояния: с него продолжают после правки. Короче —
/// больше памяти уходит на снимки, длиннее — дольше пересчёт; ответа это не меняет.
pub(super) const REEL_STEPS: usize = 60;

/// Мир вместе с тем, что о нём уже известно. Его держат и плеер, и расчёт.
pub(super) struct Course {
    pub(super) world: World,
    progress: Mutex<Progress>,
    advanced: Condvar,
    /// Что о телах спросило окно и что ему ответили.
    pub(super) answers: Answers,
    /// Сколько кадров прямо сейчас стоят из-за этого мира.
    waiting: AtomicUsize,
    /// Билет есть у каждого, кто на этот мир смотрит.
    ticket: Arc<()>,
}

#[derive(Default)]
pub(super) struct Progress {
    /// `None` — тела ещё не собраны.
    layout: Option<Arc<Layout>>,
    steps: Vec<Counted>,
    tape: Tape,
    /// Больше ничего не посчитают: всё готово или случилась беда.
    is_over: bool,
    /// Куски ленты, которые выбросили, а теперь без них не обойтись.
    wanted: BTreeSet<usize>,
    /// Расчёт сорвался: ни новых шагов, ни выброшенных кусков ждать нельзя. Здесь номер сбоя.
    broken: Option<u64>,
    /// Сбой прежнего расчёта, в котором для физики всё было так же. Сорвётся и этот — сбой не новый.
    repeats: Option<u64>,
    /// Кусок, на который смотрели последним: рядом с ним лента нужнее всего.
    looked: usize,
    /// Файл, где лежит вся лента: выброшенное берут из него, а не считают.
    kept: Option<Arc<KeptTape>>,
    /// Что взято из прежнего расчёта и почему не всё.
    basis: Option<Basis>,
    /// Сколько раз посчитанное здесь выбросили и начали заново. Куски разных расчётов в один файл не кладут.
    round: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Source {
    #[default]
    Counted,
    /// Из файла: снимков у неё нет, и продолжить её не с чего.
    Read,
}

/// Лента кусками и снимок перед каждым. Все они лежат в видеопамяти, а миры, у которых общее начало, делят их. `None`
/// вместо куска — его выбросили, чтобы не занимать память: по снимку его посчитают снова, когда до него дойдут.
#[derive(Clone, Default)]
struct Tape {
    /// Откуда она взялась: выброшенный кусок посчитанной возвращают со снимка, а прочитанной — только из файла.
    from: Source,
    reels: Vec<Option<Reel>>,
    /// Снимок перед куском. `None` — тел ещё не отпускали.
    starts: Vec<Option<Snapshot>>,
}

/// Шаг, который уже посчитан.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Counted {
    /// Отпечаток записи шага.
    pub(super) print: u64,
    /// Отпечаток всех записей от начала мира до этого шага. Одинаковые входы на одной машине дают одинаковые места.
    pub(super) chain: u64,
    /// То же для последнего шага, на котором хоть что-то сдвинулось: улёгшийся мир выглядит одинаково.
    pub(super) shown: u64,
    pub(super) news: News,
}

impl Tape {
    /// Ничего не посчитано.
    fn blank() -> Self {
        Self {
            from: Source::Counted,
            reels: Vec::new(),
            starts: vec![None],
        }
    }
}

impl Counted {
    fn is_still(&self) -> bool {
        self.news.fastest == 0.0 && self.news.spin == 0.0 && self.news.flowing == 0.0
    }
}

fn mixed(one: impl Hash, other: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    (one, other).hash(&mut hasher);
    hasher.finish()
}

/// Начало расчёта, которое переходит из прежнего мира в новый.
pub(super) struct Reusable {
    steps: Vec<Counted>,
    tape: Tape,
    kept: Option<Arc<KeptTape>>,
    /// Нашёлся шаг, который в новом мире другой.
    pub(super) has_diverged: bool,
}

impl Reusable {
    /// Сколько шагов готово.
    pub(super) const fn length(&self) -> usize {
        self.steps.len()
    }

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
        self.has_diverged = common < self.steps.len().min(length);
        if self.kept.is_some() && common < length {
            // Снимков у ленты из файла нет, продолжить её не с чего.
            return Self {
                steps: Vec::new(),
                tape: Tape::blank(),
                kept: None,
                ..self
            };
        }
        // Продолжить можно только со снимка: начало неполного куска пройдут заново.
        let (ready, reels) = if common == length {
            (common, common.div_ceil(REEL_STEPS))
        } else {
            let whole = common / REEL_STEPS;
            (whole * REEL_STEPS, whole)
        };
        self.steps.truncate(ready);
        self.tape.reels.truncate(reels);
        self.tape.starts.truncate(reels + 1);
        self
    }
}

impl Progress {
    pub(super) fn layout(&self) -> Option<&Arc<Layout>> {
        self.layout.as_ref()
    }

    pub(super) fn steps(&self) -> &[Counted] {
        &self.steps
    }

    pub(super) const fn is_over(&self) -> bool {
        self.is_over
    }

    /// Какая доля шагов посчитана.
    pub(super) fn share(&self) -> f32 {
        let Some(layout) = self.layout().filter(|_| !self.is_over) else {
            // Кончился расчёт и без тел: считать было нечего. А не начался — и тел ещё нет.
            return f32::from(u8::from(self.is_over));
        };
        self.steps.len() as f32 / (layout.last - layout.first).max(1) as f32
    }

    pub(super) const fn is_broken(&self) -> bool {
        self.broken.is_some()
    }

    pub(super) const fn break_number(&self) -> Option<u64> {
        self.broken
    }

    pub(super) fn next_wanted(&self) -> Option<usize> {
        self.wanted.first().copied()
    }

    /// Первый кусок ленты, которого сейчас нет в видеопамяти.
    pub(super) fn first_missing_reel(&self) -> Option<usize> {
        self.tape.reels.iter().position(Option::is_none)
    }

    /// Что уже посчитано, если тела те же самые. Сравнивать записи шагов долго, поэтому это копия: пока её
    /// разглядывают, прежний мир никого не задерживает. Самих мест она не копирует.
    pub(super) fn reusable(&self, layout: &Layout) -> Option<Reusable> {
        let own = self.layout()?;
        let is_same = own.print == layout.print && own.first == layout.first;
        if self.plays_rejected() {
            return None;
        }
        is_same.then(|| Reusable {
            steps: self.steps.clone(),
            tape: self.tape.clone(),
            kept: self.kept.clone().filter(|_| self.is_read()),
            has_diverged: false,
        })
    }

    /// Взята ли лента из файла целиком.
    fn is_read(&self) -> bool {
        self.tape.from == Source::Read
    }

    /// Файлу, который этот мир помнит, больше не верят.
    fn plays_rejected(&self) -> bool {
        self.kept.as_ref().is_some_and(|kept| kept.is_rejected())
    }

    /// По чему видно, что расчёт живёт: который он по счёту, собраны ли тела, сколько шагов и кусков ленты готово и кончился ли он.
    #[cfg(test)]
    pub(super) fn signs_of_life(&self) -> (u64, bool, usize, usize, bool) {
        let ready = self.tape.reels.iter().flatten().count();
        let has_bodies = self.layout.is_some();
        (
            self.round,
            has_bodies,
            self.steps.len(),
            ready,
            self.is_over,
        )
    }

    /// Который это расчёт того же мира.
    pub(super) const fn round(&self) -> u64 {
        self.round
    }

    pub(super) const fn kept(&self) -> Option<&Arc<KeptTape>> {
        self.kept.as_ref()
    }

    /// Кусок, если он сейчас в видеопамяти.
    pub(super) fn reel(&self, number: usize) -> Option<Reel> {
        self.tape.reels.get(number).cloned().flatten()
    }

    /// Снимок перед ближайшим непосчитанным шагом. `None` — считать надо с самого начала.
    pub(super) fn start(&self) -> Option<Snapshot> {
        let reel = self.steps.len() / REEL_STEPS;
        self.tape.starts.get(reel).cloned().flatten()
    }

    fn add(&mut self, print: u64, news: News) {
        let last = self.steps.last();
        let seed = self.layout.as_ref().map_or(0, |layout| layout.print);
        let chain = mixed(last.map_or(seed, |last| last.chain), print);
        let mut step = Counted {
            print,
            chain,
            shown: chain,
            news,
        };
        // Скорость гаснет в конце шага: место не меняется, только если её не было и в прошлом.
        if let Some(last) = last.filter(|last| last.is_still() && step.is_still()) {
            step.shown = last.shown;
        }
        self.steps.push(step);
    }

    /// Номер посчитанного шага, ближайшего к шагу `number`. `None` — ни одного шага ещё нет.
    fn nearest(&self, number: i64) -> Option<usize> {
        let last = self.steps.len().checked_sub(1)?;
        let first = self.layout()?.first;
        Some(usize::try_from(number - first).unwrap_or(0).min(last))
    }

    /// Где на ленте лежат места тел в конце шага `number`; за краями посчитанного — ближайшего.
    pub(super) fn place_after(&self, number: i64) -> Option<(Reel, usize)> {
        let step = self.nearest(number)?;
        let reel = self.tape.reels.get(step / REEL_STEPS)?.as_ref()?;
        Some((reel.clone(), step % REEL_STEPS))
    }

    /// Запись `track` в конце шага `number` для рисования и номер шага внутри неё. `None` — такой записи в мире нет.
    fn tape_after(
        &self,
        number: i64,
        track: Track,
        bring: Bring<'_>,
    ) -> Option<(TapePiece, usize)> {
        let step = self.nearest(number)?;
        let (number, place) = (step / REEL_STEPS, step % REEL_STEPS);
        let reel = self.tape.reels.get(number)?;
        let tape = match (bring, reel) {
            (Bring::Ready, reel) => track.of(reel.as_ref()?)?.clone().into(),
            // Посчитать это снова уже не вышло: предмет останется там, где его отпустили.
            (Bring::Later(_), None) if self.is_broken() => return None,
            (Bring::Later(way), _) => {
                track.is_in(self.layout()?.shape).then_some(())?;
                TapePiece::kept(way.to(number, track))
            }
        };
        Some((tape, place))
    }

    /// Какие куски ленты выбросили из тех, что нужны моменту `at`.
    pub(super) fn missing(&self, at: Time) -> impl Iterator<Item = usize> {
        let (step, _) = step_at(at);
        let sides = [step - 1, step].map(|number| {
            let reel = self.nearest(number)? / REEL_STEPS;
            matches!(self.tape.reels.get(reel), Some(None)).then_some(reel)
        });
        sides.into_iter().flatten()
    }

    /// Снимок, с которого начинается кусок `reel`. `None` — самое начало мира.
    pub(super) fn start_of(&self, reel: usize) -> Option<Snapshot> {
        self.tape.starts.get(reel).cloned().flatten()
    }

    /// Сколько байтов ленты лежит в видеопамяти.
    pub(super) fn bytes(&self) -> u64 {
        let reels = self.tape.reels.iter().flatten().map(Reel::bytes);
        let starts = self.tape.starts.iter().flatten();
        reels.chain(starts.map(Snapshot::flow_bytes)).sum()
    }

    #[cfg(test)]
    pub(super) fn reels(&self) -> usize {
        self.tape.reels.iter().flatten().count()
    }

    /// Кадр смотрит на кусок `reel`. `true` — соседа, до которого дойдут следующим, нет, и его только что попросили вернуть.
    /// Иначе показ вставал бы на границе каждого выброшенного куска.
    fn look_at(&mut self, reel: usize) -> bool {
        let is_backward = reel < self.looked;
        self.looked = reel;
        let next = if is_backward {
            reel.checked_sub(1)
        } else {
            Some(reel + 1)
        };
        let gone = next.filter(|next| matches!(self.tape.reels.get(*next), Some(None)));
        gone.is_some_and(|next| self.wanted.insert(next))
    }

    /// Выбрасывает далёкие куски, пока лента не уместится в `room` байтов.
    pub(super) fn shrink(&mut self, room: u64) {
        /// У кадра и у смаза всегда есть кусок, на который смотрят, и его соседи.
        const NEAREST: usize = 1;
        // Недописанный кусок трогать нельзя: расчёт ещё пишет в него.
        let written = if self.is_over {
            self.tape.reels.len()
        } else {
            self.steps.len() / REEL_STEPS
        };
        while self.bytes() > room {
            let looked = self.looked;
            let reels = self.tape.reels.iter().enumerate().take(written);
            let far = reels.filter(|(number, reel)| {
                reel.is_some() && number.abs_diff(looked) > NEAREST && !self.wanted.contains(number)
            });
            let Some((farthest, _)) = far.max_by_key(|(number, _)| number.abs_diff(looked)) else {
                return;
            };
            self.tape.reels[farthest] = None;
        }
    }

    /// Поза клипа в момент `at` и как быстро, в пикселях кадра в секунду, движется самая быстрая его точка: `reach` —
    /// насколько далеко от середины тела она бывает, в тех же пикселях; `None` — не дальше края самих тел.
    pub(super) fn posture(
        &self,
        owner: &Owner,
        at: Time,
        reach: Option<f32>,
        bring: Bring<'_>,
    ) -> Option<(Posture, f64)> {
        let layout = self.layout()?;
        let (step, part) = step_at(at);
        let sides = [step - 1, step];
        let [before, after] = sides.map(|number| {
            let (records, place) = self.tape_after(number, Track::Bodies, bring)?;
            Some(BodyRecords {
                records,
                first: place * layout.shape.bodies,
                shards: self
                    .tape_after(number, Track::Shards, bring)
                    .map(|(tape, _)| tape),
            })
        });
        let [shown, next] = sides.map(|number| Some(&self.steps[self.nearest(number)?]));
        let (shown, next) = (shown?, next?);
        let print = self.print_between(sides, part)?;
        let pixels = layout.units.pixels;
        let speed = |step: &Counted| match reach {
            None => step.news.swiftest * pixels,
            Some(reach) => step.news.fastest * pixels + step.news.spin * reach,
        };
        let pace = f64::from(speed(shown).max(speed(next)));
        let posture = Posture {
            skeleton: owner.skeleton.clone(),
            before: before?,
            after: after?,
            step: i32::try_from(step - layout.first).unwrap_or(i32::MAX),
            part,
            units: BodyUnits {
                pixels,
                shift: [0.0; 2],
            },
            leads: layout.leads_of(owner, at),
            print,
        };
        Some((posture, pace))
    }

    /// Где в видеопамяти крупинки вещества в момент `at`. `None` — их ещё нет.
    pub(super) fn flow(&self, pour: &PourView, at: Time, bring: Bring<'_>) -> Option<MatterFlow> {
        let layout = self.layout()?;
        let basin = layout.basin.as_ref()?;
        let (step, part) = step_at(at);
        // До первого шага крупинок ещё нет. Готовое вещество видно сразу: в первом кадре клипа оно там, где будет в конце
        // первого шага.
        let first = pour.stands_from.filter(|first| step <= *first);
        let sides = first.map_or([step - 1, step], |first| [first, first]);
        let step = sides[1];
        let [before, after] = sides.map(|number| {
            let (grains, place) = self.tape_after(number, Track::Grains, bring)?;
            Some((grains, place * basin.grains + pour.grains.start))
        });
        let poured = pour.poured.get(self.nearest(step)?)?;
        let units = layout.units;
        let pixels = |sides: [f32; 2]| sides.map(|side| side * units.pixels);
        Some(MatterFlow {
            before: before?,
            after: after?,
            part,
            grains: *poured as usize,
            apart: 1.0 / physics::STEPS_PER_SECOND as f32,
            corner: pixels(basin.corner),
            sides: pixels(basin.size.map(|nodes| nodes as f32 * basin.cell)),
            cell: basin.cell * units.pixels,
            print: mixed(self.print_between(sides, part)?, pour.grains.start),
        })
    }

    /// Дым клипа вокруг момента `at`: две записи ленты и что между ними.
    pub(super) fn smoke(&self, puff: &PuffView, at: Time, bring: Bring<'_>) -> Option<GasFlow> {
        let layout = self.layout()?;
        let air = layout.air.as_ref()?;
        let (step, part) = step_at(at);
        // Дым, в который предмет превратился разом, виден с первого же кадра клипа.
        let first = puff.stands_from.filter(|first| step <= *first);
        let sides = first.map_or([step - 1, step], |first| [first, first]);
        let layers = air.clips.len();
        let [before, after] = sides.map(|number| {
            let (tape, place) = self.tape_after(number, Track::Gas, bring)?;
            let words = air.words();
            Some((tape, place * words + puff.layer * (words / layers)))
        });
        let [first, count] = air.shown;
        // Клетки дыма вдвое мельче клеток воздуха.
        let cell = air.cell / Air::FINER as f32;
        let pixels = layout.units.pixels;
        Some(GasFlow {
            before: before?,
            after: after?,
            part,
            size: count,
            corner: [0, 1].map(|axis| (air.corner[axis] + first[axis] as f32 * cell) * pixels),
            sides: count.map(|side| side as f32 * cell * pixels),
            burns: puff.burns,
            print: mixed(self.print_between(sides, part)?, puff.layer),
        })
    }

    /// Вода слоя `layer` вокруг момента `at`: две записи ленты и что между ними.
    pub(super) fn waves(&self, layer: usize, at: Time, bring: Bring<'_>) -> Option<WaveFlow> {
        let layout = self.layout()?;
        let pond = layout.pond.as_ref()?;
        let (step, part) = step_at(at);
        let sides = [step - 1, step];
        let words = pond.words();
        let own = words / pond.clips.len();
        let [before, after] = sides.map(|number| {
            let (tape, place) = self.tape_after(number, Track::Waves, bring)?;
            Some((tape, place * words + layer * own))
        });
        let [first, count] = pond.shown;
        let pixels = layout.units.pixels;
        Some(WaveFlow {
            before: before?,
            after: after?,
            part,
            size: count,
            cell: pond.cell,
            corner: [0, 1]
                .map(|axis| (pond.corner[axis] + first[axis] as f32 * pond.cell) * pixels),
            sides: count.map(|side| side as f32 * pond.cell * pixels),
            print: mixed(self.print_between(sides, part)?, layer),
        })
    }

    /// Отпечаток мест между концами двух соседних шагов.
    fn print_between(&self, sides: [i64; 2], part: f32) -> Option<u64> {
        let [shown, next] = sides.map(|number| Some(self.steps[self.nearest(number)?].shown));
        let (shown, next) = (shown?, next?);
        Some(if shown == next {
            shown
        } else {
            mixed((shown, next), part.to_bits())
        })
    }

    /// Все ли шаги до момента `at` посчитаны.
    pub(super) fn covers(&self, at: Time) -> bool {
        let is_there = self.layout().is_some_and(|layout| {
            let last = (step_at(at).0 + 1).min(layout.last);
            layout.first + self.steps.len() as i64 >= last
        });
        self.is_over || is_there
    }

    pub(super) const fn basis(&self) -> Option<&Basis> {
        self.basis.as_ref()
    }

    /// Докуда дошёл расчёт.
    pub(super) fn ready(&self) -> Option<Time> {
        let layout = self.layout()?;
        Some(moment_of(layout.first + self.steps.len() as i64))
    }

    /// Удары в конце шага `number`. `None` — его ещё не посчитали.
    pub(super) fn hits_at(&self, number: i64) -> Option<&[Knock]> {
        let place = usize::try_from(number - self.layout()?.first).ok()?;
        Some(&self.steps.get(place)?.news.hits)
    }
}

impl Course {
    pub(super) fn new(world: World) -> Self {
        Self {
            world,
            progress: Mutex::default(),
            advanced: Condvar::new(),
            answers: Answers::default(),
            waiting: AtomicUsize::new(0),
            ticket: Arc::default(),
        }
    }

    pub(super) fn ticket(&self) -> Arc<()> {
        self.ticket.clone()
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

    /// Тела собраны. `ready` — начало, которое подошло от прежнего мира.
    pub(super) fn begin(&self, layout: Arc<Layout>, ready: Option<Reusable>) {
        let mut progress = self.progress();
        progress.layout = Some(layout);
        let ready = ready.map(|ready| (ready.steps, ready.tape, ready.kept));
        let ready = ready.unwrap_or_else(|| (Vec::new(), Tape::blank(), None));
        if ready.0.len() < progress.steps.len() {
            progress.round += 1;
            self.answers.starts_again(progress.round);
        }
        (progress.steps, progress.tape, progress.kept) = ready;
        self.advanced.notify_all();
    }

    /// Всё уже посчитано и лежит в файле: в видеопамять куски вернутся, когда до них дойдут.
    pub(super) fn begin_read(&self, layout: Arc<Layout>, kept: Arc<KeptTape>) {
        let mut progress = self.progress();
        progress.layout = Some(layout);
        progress.steps = kept.steps().to_vec();
        progress.tape = Tape {
            from: Source::Read,
            reels: vec![None; progress.steps.len().div_ceil(REEL_STEPS)],
            starts: vec![None],
        };
        progress.kept = Some(kept);
        self.advanced.notify_all();
    }

    pub(super) fn rests_on(&self, basis: Basis) {
        self.progress().basis = Some(basis);
    }

    /// Прежний расчёт того же самого сорвался вот так.
    pub(super) fn may_repeat(&self, number: Option<u64>) {
        self.progress().repeats = number;
    }

    /// Готовый расчёт записали: теперь и он вернётся с диска.
    pub(super) fn keep(&self, kept: Arc<KeptTape>) {
        self.progress().kept = Some(kept);
    }

    /// Негодный файл перестаёт быть источником целиком: его целые куски с посчитанными здесь не складывают.
    pub(super) fn plays_rejected(&self) -> bool {
        self.progress().plays_rejected()
    }

    /// Файл прочесть не вышло или ему больше не верят. `true` — лента была только в нём, и считать придётся с начала.
    pub(super) fn lose_kept(&self) -> bool {
        let mut progress = self.progress();
        let is_lost = progress.is_read();
        progress.kept = None;
        if is_lost {
            progress.steps.clear();
            progress.tape = Tape::blank();
            progress.wanted.clear();
            progress.is_over = false;
            progress.round += 1;
            self.answers.starts_again(progress.round);
        }
        self.advanced.notify_all();
        is_lost
    }

    /// Просит вернуть кусок `number`, если его нет в видеопамяти.
    pub(super) fn want_reel(&self, number: usize) {
        self.progress().wanted.insert(number);
    }

    /// Следующий кусок ленты: пока на нём ничего нет, его никто не читает.
    pub(super) fn add_reel(&self, reel: Reel) {
        self.progress().tape.reels.push(Some(reel));
    }

    /// Просит вернуть выброшенные куски, нужные этим моментам, и говорит, есть ли такие.
    pub(super) fn want(&self, moments: &[Time]) -> bool {
        let mut progress = self.progress();
        let missing: Vec<usize> = moments
            .iter()
            .flat_map(|at| progress.missing(*at))
            .collect();
        progress.wanted.extend(&missing);
        !missing.is_empty()
    }

    /// Какой кусок возвращать следующим.
    pub(super) fn next_wanted(&self) -> Option<usize> {
        self.progress().next_wanted()
    }

    pub(super) fn restore(&self, number: usize, reel: Reel) {
        let mut progress = self.progress();
        progress.tape.reels[number] = Some(reel);
        progress.wanted.remove(&number);
        self.advanced.notify_all();
    }

    /// Досчитать или вернуть выброшенное не вышло: предметы останутся там, где их застал отказ.
    /// `number` — который это сбой, если он новый. Сорвавшееся уже однажды остаётся при своём номере.
    pub(super) fn give_up(&self, number: u64) {
        let mut progress = self.progress();
        progress.wanted.clear();
        let number = progress.repeats.unwrap_or(number);
        progress.broken.get_or_insert(number);
        self.advanced.notify_all();
    }

    /// Ещё несколько шагов: отпечаток записи каждого и что о нём рассказала видеокарта. `kept` — снимок после них.
    pub(super) fn add(&self, steps: impl IntoIterator<Item = (u64, News)>, kept: Option<Snapshot>) {
        let mut progress = self.progress();
        for (print, news) in steps {
            progress.add(print, news);
        }
        if let Some(kept) = kept {
            progress.tape.starts.push(Some(kept));
        }
        self.advanced.notify_all();
    }

    /// Больше шагов не будет.
    pub(super) fn finish(&self) {
        self.progress().is_over = true;
        self.advanced.notify_all();
    }

    /// Ждёт, пока посчитают шаг, в который попадает `at`.
    pub(super) fn wait_for(&self, at: Time) -> MutexGuard<'_, Progress> {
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
            progress = self.nap(progress);
        }
    }

    /// Кусок ленты `reel`, который читает кадр в момент `at`: выброшенный посчитают снова. `ask` будит расчёт. `None` —
    /// вернуть его не вышло.
    pub(super) fn wait_for_reel(&self, at: Time, reel: usize, ask: impl Fn()) -> Option<Reel> {
        let mut place = None;
        loop {
            let mut progress = self.wait_for(at);
            let own = matches!(progress.tape.reels.get(reel), Some(None)).then_some(reel);
            let missing: Vec<usize> = progress.missing(at).chain(own).collect();
            if missing.is_empty() || progress.is_broken() {
                let (step, _) = step_at(at);
                let looked = progress.nearest(step).unwrap_or(0) / REEL_STEPS;
                if progress.look_at(looked) {
                    // Кадр уже есть и ждать не будет: следующий кусок вернут, пока показывают этот.
                    drop(progress);
                    ask();
                    // Пока замка не было, соседний зритель мог увести ленту в другое место.
                    continue;
                }
                return progress.reel(reel);
            }
            place.get_or_insert_with(|| Queued::new(&self.waiting));
            let is_new = missing.iter().any(|reel| !progress.wanted.contains(reel));
            progress.wanted.extend(missing);
            if is_new {
                // Расчёт берёт те же замки в другом порядке.
                drop(progress);
                ask();
                continue;
            }
            drop(self.nap(progress));
        }
    }

    /// Засыпает до новостей расчёта.
    fn nap<'a>(&'a self, progress: MutexGuard<'a, Progress>) -> MutexGuard<'a, Progress> {
        /// Просыпаться время от времени надёжнее, чем верить, что разбудят.
        const NAP: Duration = Duration::from_millis(200);
        let woken = self.advanced.wait_timeout(progress, NAP);
        woken.unwrap_or_else(PoisonError::into_inner).0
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
