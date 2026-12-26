//! Состояния инструментов с памятью: то, из которого рисуют, и снимки, чтобы не считать с начала.
use super::{
    Forged, Kept, MOST_BYTES, Sizes, Standing, Work, bound,
    forge::{GROUP, Order},
    knob_values,
};
use crate::{
    effect_cost::EffectCost,
    error::{EngineError, Result},
    render::{fusion::Parameters, machine::QuadsProgram, passes::Passes},
    timeline::{Past, PastStep},
};
use effect_catalog::{Effect, Fingerprint, Machine, Settings, Shader};
use gpu::{Buffer, CanvasPool, Compute, Gpu, Graph, Purpose, Submission};
use std::{
    collections::{HashMap, hash_map::Entry},
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    time::Duration,
};

/// Снимок раз в столько шагов: до любого места от него расчёт короткий.
const SNAPSHOT: u32 = 60;
/// Когда идут назад, снимки нужны чаще: каждый кадр начинается чуть раньше прежнего.
const SNAPSHOT_BACKWARD: u32 = 8;
/// Сколько видеопамяти можно занять снимками одного расчёта.
const ROOM: u64 = 512 * 1024 * 1024;
/// Сколько кадров расчёт живёт, пока его никто не рисует.
const IDLE_FRAMES: u64 = 120;
/// Дольше одна отправка не длится и на самой слабой видеокарте: драйвер сбросил бы её раньше.
pub(super) const PATIENCE: Duration = Duration::from_secs(10);

/// Что нужно знать о показанном моменте.
#[derive(Clone, Copy)]
pub(in crate::render) struct Need<'a> {
    pub(in crate::render) past: &'a Past,
    pub(in crate::render) cost: EffectCost,
    /// Стороны картинки в точках проекта.
    pub(in crate::render) sides: [f64; 2],
    pub(in crate::render) frame: u64,
}

/// Чем один расчёт отличается от другого. Отпечаток прошлого входит сюда целиком: два экземпляра одной графики с разными
/// ручками считаются порознь.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct RunKey {
    effect: Fingerprint,
    owner: u64,
    print: u64,
    sides: [u64; 2],
}

impl RunKey {
    pub(super) fn of(effect: &Effect, need: Need<'_>) -> Self {
        Self {
            effect: effect.fingerprint(),
            owner: need.past.0.owner(),
            print: need.past.0.print(),
            sides: need.sides.map(f64::to_bits),
        }
    }
}

struct State {
    memories: Vec<Kept>,
    done: u32,
    /// Содержимое известно. Сорвавшаяся отправка оставляет его каким угодно.
    is_sound: bool,
    /// В каком кадре из него рисовали последний раз.
    drawn: u64,
}

/// Снимок не меняется, поэтому после правки его берёт и новый расчёт — если до него всё шло так же.
#[derive(Clone)]
struct Snapshot {
    memories: Vec<Kept>,
    done: u32,
    /// Отпечаток всех шагов до него.
    print: u64,
}

pub(super) struct Run {
    pub(super) work: Arc<Work>,
    pub(super) sizes: Sizes,
    /// Обычно одно. Второе появляется, когда расчёт виден в кадре дважды, в разные моменты.
    states: Vec<State>,
    snapshots: Vec<Snapshot>,
    /// Последнее показанное место: по нему видно, что идут назад.
    shown: u32,
    used: u64,
}

pub(in crate::render) struct MachineStore {
    pub(super) forged: Forged,
    runs: HashMap<RunKey, Run>,
    /// Своих холстов расчёту не нужно, но граф просит, откуда их брать.
    pub(super) pool: CanvasPool,
    pub(super) room: u64,
    /// Сколько шагов сделано: по этому числу тесты видят, что лишнего не считали.
    #[cfg(test)]
    pub(super) worked: u64,
}

impl Default for MachineStore {
    fn default() -> Self {
        Self {
            forged: Forged::default(),
            runs: HashMap::new(),
            pool: CanvasPool::default(),
            room: ROOM,
            #[cfg(test)]
            worked: 0,
        }
    }
}

impl MachineStore {
    pub(in crate::render) fn clear(&mut self) {
        self.runs.clear();
    }

    /// Забывает расчёты, которых давно не видно.
    pub(in crate::render) fn begin_frame(&mut self, frame: u64) {
        self.runs.retain(|_, run| run.used + IDLE_FRAMES > frame);
    }

    /// Доводит расчёт до показанного момента. `None` — эффект памяти не просит.
    pub(in crate::render) fn standing(
        &mut self,
        passes: &mut Passes,
        effect: &Arc<Effect>,
        need: Need<'_>,
    ) -> Result<Option<Arc<Standing>>> {
        let Some(machine) = effect.machine() else {
            return Ok(None);
        };
        let key = RunKey::of(effect, need);
        let work = self.forged.work(passes, effect, machine)?;
        if !self.runs.contains_key(&key) {
            let run = self.started(effect, work, key, need)?;
            self.runs.insert(key, run);
        }
        let Entry::Occupied(mut entry) = self.runs.entry(key) else {
            return Ok(None);
        };
        let run = entry.get_mut();
        run.used = need.frame;
        let clock = need.past.0.clock();
        let gpu = passes.gpu().clone();
        let mut walk = Walk::new(gpu, &mut self.pool, machine, need, self.room);
        let place = run.follow(&mut walk, clock.done)?;
        #[cfg(test)]
        {
            self.worked += walk.batch.worked;
        }
        run.shown = clock.done;
        let last = need.past.0.step(clock.done.saturating_sub(1));
        let rows = walk.rows(&run.sizes, &last, clock.done.saturating_sub(1), clock.part);
        let moment = walk.gpu.create_geometry(&[bytemuck::cast_slice(&rows)])?;
        Ok(Some(Arc::new(Standing {
            effect: Arc::clone(effect),
            memories: run.states[place].memories.clone(),
            sizes: run.sizes.clone(),
            rows,
            moment,
            height: need.sides[1],
        })))
    }

    /// Шейдер прохода, который рисует прямоугольники по памяти `over`.
    pub(in crate::render) fn quads(
        &mut self,
        passes: &mut Passes,
        effect: &Effect,
        shader: (&Shader, usize),
    ) -> Result<QuadsProgram> {
        self.forged.quads(passes, effect, shader)
    }

    /// Новый расчёт. Снимки того же эффекта до первой перемены остаются в деле, а сами прежние расчёты уходят: пока
    /// крутят ручку, их набралось бы на всю видеопамять.
    pub(super) fn started(
        &mut self,
        effect: &Arc<Effect>,
        work: Arc<Work>,
        key: RunKey,
        need: Need<'_>,
    ) -> Result<Run> {
        let first = need.past.0.step(0).settings;
        let [width, height] = need.sides;
        let machine = effect.machine().ok_or_else(|| lost("память эффекта"))?;
        let sizes = Sizes::of(machine, &first, width / height.max(1.0));
        let bytes = work.bytes(machine, &sizes);
        if bytes > MOST_BYTES {
            return Err(gpu::GpuError::Shader {
                label: format!("{}/effect.toml", effect.id()),
                fault: format!(
                    "the memory takes {} MB, the limit is {} MB",
                    bytes >> 20,
                    MOST_BYTES >> 20
                )
                .into(),
            }
            .into());
        }
        let is_kin = |other: &RunKey, run: &Run| {
            other.owner == key.owner
                && other.sides == key.sides
                && other.effect == key.effect
                && run.sizes == sizes
        };
        let known = self.runs.iter().filter(|(other, run)| is_kin(other, run));
        let known = known.max_by_key(|(_, run)| run.used);
        let snapshots =
            known.map_or_else(Vec::new, |(_, run)| still_true(&run.snapshots, need.past));
        self.runs
            .retain(|other, run| other.owner != key.owner || run.used + 1 >= need.frame);
        Ok(Run {
            work,
            sizes,
            states: Vec::new(),
            snapshots,
            shown: 0,
            used: need.frame,
        })
    }
}

fn lost(what: &str) -> EngineError {
    EngineError::Gpu(format!("{what}: не найдена").into())
}

/// Отпечаток шагов подряд: каждый следующий помнит прежние.
struct Trail {
    print: u64,
    /// Отпечаток последних значений ручек: обычно они не меняются, и считать их снова незачем.
    settings: Option<(Settings, u64)>,
}

impl Trail {
    const fn from(print: u64) -> Self {
        Self {
            print,
            settings: None,
        }
    }

    fn pass(&mut self, step: &PastStep) {
        let known = self.settings.take();
        let (settings, print) = known
            .filter(|(settings, _)| *settings == step.settings)
            .unwrap_or_else(|| {
                let mut mark = DefaultHasher::new();
                format!("{:?}", step.settings.values()).hash(&mut mark);
                (step.settings.clone(), mark.finish())
            });
        let air = [step.wind, step.gravity].map(|way| way.map(f32::to_bits));
        let mut mark = DefaultHasher::new();
        (self.print, print, air, step.seconds.to_bits()).hash(&mut mark);
        self.print = mark.finish();
        self.settings = Some((settings, print));
    }
}

/// Снимки, до которых новое прошлое идёт так же, как прежнее.
fn still_true(snapshots: &[Snapshot], past: &Past) -> Vec<Snapshot> {
    let mut sorted = snapshots.to_vec();
    sorted.sort_unstable_by_key(|known| known.done);
    let mut trail = Trail::from(0);
    let mut number = 0;
    let mut kept = Vec::new();
    for known in sorted {
        while number < known.done {
            trail.pass(&past.0.step(number));
            number += 1;
        }
        if trail.print != known.print {
            break;
        }
        kept.push(known);
    }
    kept
}

/// Дорога от одного места расчёта до другого.
pub(super) struct Walk<'a> {
    pub(super) gpu: Gpu,
    pool: &'a mut CanvasPool,
    machine: &'a Machine,
    need: Need<'a>,
    room: u64,
    pub(super) batch: Batch,
    pub(super) last: Option<Submission>,
}

/// Команды, которые уйдут одной отправкой.
#[derive(Default)]
pub(super) struct Batch {
    rows: Vec<[f32; 4]>,
    work: Vec<Portion>,
    /// Сколько наносекунд они займут по расчёту.
    spent: f64,
    /// Последние ручки каждого шага и где они лежат: без перемен их кладут один раз.
    packed: HashMap<usize, (Parameters, u32)>,
    #[cfg(test)]
    worked: u64,
}

struct Portion {
    /// Номер шага в описании.
    step: usize,
    order: Order,
    memories: Vec<Buffer>,
}

impl<'a> Walk<'a> {
    pub(super) fn new(
        gpu: Gpu,
        pool: &'a mut CanvasPool,
        machine: &'a Machine,
        need: Need<'a>,
        room: u64,
    ) -> Self {
        Self {
            gpu,
            pool,
            machine,
            need,
            room,
            batch: Batch::default(),
            last: None,
        }
    }

    /// Ставит в очередь одно действие `place` над первыми `count` местами его памяти.
    pub(super) fn only(
        &mut self,
        run: &Run,
        (memories, place): (&[Kept], usize),
        step: &PastStep,
        count: u32,
    ) -> Result<()> {
        let values = self.values(run, place, step)?;
        let now = self.now_line(run, step, 0);
        let program = &run.work.steps[place];
        let params = self.batch.params(place, &program.form, &values);
        self.batch.work.push(Portion {
            step: place,
            order: Order {
                now,
                params,
                turn: 0,
                first: 0,
                count,
            },
            memories: bound(memories, &program.slots),
        });
        Ok(())
    }

    /// Ручки действия `place` на этом шаге.
    fn values(&self, run: &Run, place: usize, step: &PastStep) -> Result<Parameters> {
        let own = &self.machine.steps()[place];
        let fixed = |field: &str| own.value(field).cloned();
        let about = (own.shader().label(), self.need.sides[1]);
        Ok(knob_values(
            &step.settings,
            fixed,
            &run.work.steps[place].form,
            about,
        )?)
    }

    fn rows(&self, sizes: &Sizes, step: &PastStep, number: u32, part: f32) -> super::Rows {
        let dt = 1.0 / self.machine.steps_per_second() as f32;
        let [width, height] = self.need.sides;
        let clock = [step.seconds, dt, part, (width / height.max(1.0)) as f32];
        let ([wind_x, wind_y], [pull_x, pull_y]) = (step.wind, step.gravity);
        sizes.rows(clock, [wind_x, wind_y, pull_x, pull_y], number)
    }

    /// Ставит в очередь один шаг расчёта целиком: все действия и все их повторы.
    fn advance(&mut self, run: &Run, state: &mut State, step: &PastStep) -> Result<()> {
        let machine = self.machine;
        let mut now = self.now_line(run, step, state.done);
        let mut sent = self.batch.work.is_empty();
        #[cfg(test)]
        {
            self.batch.worked += 1;
        }
        for (place, own) in machine.steps().iter().enumerate() {
            if !step.settings.steps(own) {
                continue;
            }
            let program = &run.work.steps[place];
            let over = machine
                .place_of(own.over())
                .ok_or_else(|| lost("память шага"))?;
            let values = self.values(run, place, step)?;
            let count = run.sizes.count(over);
            for turn in 0..step.settings.count(own.repeat()) {
                for turned in own.turns() {
                    let kept = machine
                        .place_of(*turned)
                        .map(|place| &mut state.memories[place]);
                    if let Some(Kept {
                        current,
                        before: Some(before),
                    }) = kept
                    {
                        std::mem::swap(current, before);
                    }
                }
                let mut first = 0;
                while first < count {
                    let fits = self.need.cost.items_at_once(place, self.batch.spent);
                    if fits == 0 {
                        self.send(run, None)?;
                        sent = true;
                        continue;
                    }
                    if std::mem::take(&mut sent) {
                        now = self.now_line(run, step, state.done);
                    }
                    let params = self.batch.params(place, &program.form, &values);
                    let part = (count - first).min(fits);
                    self.batch.spent += self.need.cost.items_time(place, part);
                    self.batch.work.push(Portion {
                        step: place,
                        order: Order {
                            now,
                            params,
                            turn,
                            first,
                            count: part,
                        },
                        memories: bound(&state.memories, &program.slots),
                    });
                    first += part;
                }
            }
        }
        state.done += 1;
        Ok(())
    }

    fn now_line(&mut self, run: &Run, step: &PastStep, number: u32) -> u32 {
        let rows = self.rows(&run.sizes, step, number, 0.0);
        let line = self.batch.rows.len() as u32;
        self.batch.rows.extend(rows);
        line
    }

    /// Отправляет накопленное, а следом — копию состояния.
    pub(super) fn send(&mut self, run: &Run, copy: Option<(&[Kept], &[Kept])>) -> Result<()> {
        // По одной отправке за раз: между ними видеокарта успевает показать окно.
        if let Some(last) = self.last.take() {
            self.gpu.wait(last, PATIENCE)?;
        }
        let batch = std::mem::take(&mut self.batch);
        #[cfg(test)]
        {
            self.batch.worked = batch.worked;
        }
        let mut graph = Graph::default();
        if !batch.work.is_empty() {
            let rows = self
                .gpu
                .create_geometry(&[bytemuck::cast_slice(&batch.rows)])?;
            for portion in batch.work {
                for memory in &portion.memories {
                    graph.hold(memory);
                }
                let program = &run.work.steps[portion.step];
                graph.compute(Compute {
                    label: program.pipeline.label().to_owned(),
                    pipeline: program.pipeline.clone(),
                    inputs: Vec::new(),
                    buffers: std::iter::once(rows.clone())
                        .chain(portion.memories)
                        .collect(),
                    parameters: bytemuck::bytes_of(&portion.order).to_vec(),
                    groups: [portion.order.count.div_ceil(GROUP), 1, 1],
                });
            }
        }
        let mut copied = Ok(());
        let report = graph.run(&self.gpu, self.pool, |recorder| {
            let Some((from, to)) = copy else { return };
            let pairs = buffers(from).zip(buffers(to));
            copied = { pairs }.try_for_each(|(from, to)| recorder.copy_buffer(from, to));
        })?;
        copied?;
        self.last = Some(report.submission);
        Ok(())
    }

    /// Чистая память.
    pub(super) fn empty(&mut self, run: &Run) -> Result<Vec<Kept>> {
        let memories = self.vacant(run)?;
        Graph::default().run(&self.gpu, self.pool, |recorder| {
            for buffer in buffers(&memories) {
                recorder.clear_buffer(buffer);
            }
        })?;
        Ok(memories)
    }

    /// Память с неизвестным содержимым.
    fn vacant(&self, run: &Run) -> Result<Vec<Kept>> {
        let memories = self.machine.memories().iter().enumerate();
        let kept = memories.map(|(place, memory)| {
            let bytes = u64::from(run.sizes.count(place)) * run.work.item_bytes[place];
            let create = || self.gpu.create_storage(Purpose::Simulation, bytes);
            Ok(Kept {
                current: create()?,
                before: memory.turns().then(create).transpose()?,
            })
        });
        kept.collect()
    }
}

fn buffers(memories: &[Kept]) -> impl Iterator<Item = &Buffer> {
    memories.iter().flat_map(Kept::buffers)
}

impl Batch {
    /// Где в строках лежат ручки шага `place`.
    fn params(
        &mut self,
        place: usize,
        form: &super::forge::ParamsForm,
        values: &Parameters,
    ) -> u32 {
        if let Some((known, line)) = self.packed.get(&place)
            && known == values
        {
            return *line;
        }
        let line = form.pack(values, &mut self.rows);
        self.packed.insert(place, (values.clone(), line));
        line
    }
}

/// С чего начать.
enum Start {
    Going(usize),
    Snapshot(usize),
    Empty,
}

impl Run {
    /// Доводит расчёт до `wanted` шагов и отдаёт место состояния, из которого рисовать этот кадр.
    fn follow(&mut self, walk: &mut Walk<'_>, wanted: u32) -> Result<usize> {
        let frame = walk.need.frame;
        let is_backward = wanted < self.shown && self.shown - wanted < SNAPSHOT * 2;
        let every = if is_backward {
            SNAPSHOT_BACKWARD
        } else {
            SNAPSHOT
        };
        let (place, mut trail) = self.stand(walk, wanted)?;
        // Состояние вынимают: пока отправка не удалась, рисовать из него нельзя.
        self.states[place].is_sound = false;
        let mut state = State {
            memories: self.states[place].memories.clone(),
            ..self.states[place]
        };
        while state.done < wanted {
            let step = walk.need.past.0.step(state.done);
            trail.pass(&step);
            walk.advance(self, &mut state, &step)?;
            if state.done.is_multiple_of(every) {
                let snapshot = self.room_for_snapshot(walk, state.done, trail.print);
                let copy = snapshot
                    .as_ref()
                    .map(|to| (&state.memories[..], &to.memories[..]));
                walk.send(self, copy)?;
                self.snapshots.extend(snapshot);
            }
        }
        if !walk.batch.work.is_empty() {
            walk.send(self, None)?;
        }
        state.is_sound = true;
        state.drawn = frame;
        self.states[place] = state;
        Ok(place)
    }

    /// Состояние, с которого ближе всего до `wanted`, и отпечаток пройденного до него.
    fn stand(&mut self, walk: &mut Walk<'_>, wanted: u32) -> Result<(usize, Trail)> {
        let frame = walk.need.frame;
        // Из состояния, которое ведёт этот же кадр, ещё не рисовали: сдвигать его нельзя.
        let is_free = |known: &State| known.drawn != frame || known.done == wanted;
        let live = self.states.iter().enumerate();
        let live = live
            .filter(|(_, known)| known.is_sound && known.done <= wanted && is_free(known))
            .max_by_key(|(_, known)| known.done)
            .map(|(place, known)| (place, known.done));
        let saved = self.snapshots.iter().enumerate();
        let saved = saved
            .filter(|(_, known)| known.done <= wanted)
            .max_by_key(|(_, known)| known.done)
            .map(|(place, known)| (place, known.done));
        let start = match (live, saved) {
            (Some((place, done)), saved) if saved.is_none_or(|(_, known)| known <= done) => {
                Start::Going(place)
            }
            (_, Some((place, _))) => Start::Snapshot(place),
            _ => Start::Empty,
        };
        let (memories, done) = match start {
            Start::Going(place) => {
                let done = self.states[place].done;
                return Ok((place, self.trail_to(walk, done)));
            }
            Start::Snapshot(saved) => {
                let place = self.locked(walk)?;
                let known = self.snapshots[saved].clone();
                let memories = self.states[place].memories.clone();
                self.states[place].is_sound = false;
                walk.send(self, Some((&known.memories, &memories)))?;
                (place, known.done)
            }
            Start::Empty => {
                let memories = walk.empty(self)?;
                let place = self.vacant_place(frame);
                match place {
                    Some(place) => self.states[place].memories = memories,
                    None => self.states.push(State {
                        memories,
                        done: 0,
                        is_sound: false,
                        drawn: 0,
                    }),
                }
                (place.unwrap_or(self.states.len() - 1), 0)
            }
        };
        self.states[memories].done = done;
        Ok((memories, self.trail_to(walk, done)))
    }

    /// Отпечаток шагов до `done`: от ближайшего снимка, а не с начала.
    fn trail_to(&self, walk: &Walk<'_>, done: u32) -> Trail {
        let known = self.snapshots.iter().filter(|known| known.done <= done);
        let known = known.max_by_key(|known| known.done);
        let (from, print) = known.map_or((0, 0), |known| (known.done, known.print));
        let mut trail = Trail::from(print);
        for number in from..done {
            trail.pass(&walk.need.past.0.step(number));
        }
        trail
    }

    fn vacant_place(&self, frame: u64) -> Option<usize> {
        self.states.iter().position(|known| known.drawn != frame)
    }

    /// Место, которое не рисует ни один слой этого кадра.
    fn locked(&mut self, walk: &Walk<'_>) -> Result<usize> {
        if let Some(place) = self.vacant_place(walk.need.frame) {
            return Ok(place);
        }
        self.states.push(State {
            memories: walk.vacant(self)?,
            done: 0,
            is_sound: false,
            drawn: 0,
        });
        Ok(self.states.len() - 1)
    }

    /// Память под снимок. `None` — он уже есть или негде: без снимка расчёт лишь начнётся раньше. Когда места нет,
    /// уступает самый далёкий.
    fn room_for_snapshot(&mut self, walk: &Walk<'_>, done: u32, print: u64) -> Option<Snapshot> {
        if self.snapshots.iter().any(|known| known.done == done) {
            return None;
        }
        let bytes = self.work.bytes(walk.machine, &self.sizes).max(1);
        let most = usize::try_from(walk.room / bytes).unwrap_or(usize::MAX);
        if most == 0 {
            return None;
        }
        while self.snapshots.len() >= most {
            let away = |at: &usize| self.snapshots[*at].done.abs_diff(done);
            let farthest = (0..self.snapshots.len()).max_by_key(away)?;
            self.snapshots.swap_remove(farthest);
        }
        match walk.vacant(self) {
            Ok(memories) => Some(Snapshot {
                memories,
                done,
                print,
            }),
            Err(_) => {
                // Видеопамять кончилась. Снимки — самое ненужное, что здесь есть.
                self.snapshots.clear();
                None
            }
        }
    }
}
