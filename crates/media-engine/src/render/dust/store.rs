//! Состояния частиц в видеопамяти: то, из которого сейчас рисуют, и снимки, чтобы не считать с начала.
use super::{
    super::{ClipPath, FrameRenderer, LayerIssue, Scene, lead::Leads, passes::Passes},
    deck::{Deck, Easel, Shown},
};
use crate::{
    error::Result,
    timeline::{
        DustClock, DustContent, DustPlan, History, PixelSize, STEPS_PER_SECOND, Sight, ToldStep,
    },
};
use gpu::{Buffer, CanvasPool, Compute, Graph, Purpose, Submission};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

/// Байтов на частицу: столько занимает `Grain` в шейдере.
const GRAIN_BYTES: u64 = 48;

/// Столько шагов частиц видеокарта проходит за одну отправку: это десятки миллисекунд. Занять её надолго — значит
/// остановить весь экран.
const GRAIN_STEPS: u64 = 8_000_000;

/// Снимок раз в столько шагов: до любого места от него не больше секунды расчёта.
const SNAPSHOT: u32 = 60;
/// Когда идут назад, снимки нужны чаще: каждый кадр начинается чуть раньше прежнего.
const SNAPSHOT_BACKWARD: u32 = 8;

/// Столько частиц берёт одна группа вычисления: `workgroup_size` в шейдере.
const GROUP: u32 = 256;

/// Сколько кадров облако живёт, пока его никто не рисует.
const IDLE_FRAMES: u64 = 120;

/// Дольше одна отправка не длится и на самой слабой видеокарте: драйвер сбросил бы её раньше.
const PATIENCE: Duration = Duration::from_secs(10);

/// Готовое состояние: из него можно рисовать.
pub(super) struct Standing {
    /// `None` — частиц у клипа не бывает.
    pub(super) grains: Option<Buffer>,
    pub(super) plan: DustPlan,
    pub(super) clock: DustClock,
    /// Сколько всего частиц родилось.
    pub(super) born: u32,
}

struct State {
    grains: Buffer,
    /// Сколько шагов пройдено.
    step: u32,
    /// С какого шага считали: рождённых раньше здесь нет.
    since: u32,
    /// Отпечаток всех шагов до этого.
    print: u64,
    /// В каком кадре из него рисовали последний раз.
    drawn: u64,
}

struct Cloud {
    plan: DustPlan,
    /// Обычно одно. Второе появляется, когда клип виден в кадре дважды, в разные моменты.
    states: Vec<State>,
    snapshots: Vec<State>,
    spare: Vec<Buffer>,
    /// Силуэты тех, с кем облако встречается.
    deck: Deck,
    /// Последний показанный шаг: по нему видно, что идут назад.
    shown: u32,
    /// Последний кадр, где клип был виден.
    used: u64,
    #[cfg(test)]
    worked: u64,
}

pub(in crate::render) struct DustStore {
    clouds: HashMap<ClipPath, Cloud>,
    /// Своих холстов расчёту не нужно, но граф просит, откуда их брать.
    pool: CanvasPool,
    /// Сколько байтов можно занять снимками одного облака.
    room: u64,
    /// Сколько частиц прошли через шаги: по этому числу тесты видят, что лишнего не считали.
    #[cfg(test)]
    pub(super) worked: u64,
    /// Сколько нарисовано силуэтов.
    #[cfg(test)]
    pub(super) sights: u64,
}

impl Default for DustStore {
    fn default() -> Self {
        /// Снимков на полгигабайта хватает и миллиону частиц на шестнадцать секунд.
        const ROOM: u64 = 512 * 1024 * 1024;
        Self {
            clouds: HashMap::new(),
            pool: CanvasPool::default(),
            room: ROOM,
            #[cfg(test)]
            worked: 0,
            #[cfg(test)]
            sights: 0,
        }
    }
}

impl DustStore {
    pub(in crate::render) fn clear(&mut self) {
        self.clouds.clear();
    }

    /// Забывает облака, которых давно не видно.
    pub(in crate::render) fn begin_frame(&mut self, frame: u64) {
        self.clouds
            .retain(|_, cloud| cloud.used + IDLE_FRAMES > frame);
    }

    /// Доводит расчёт клипа до показанного момента. `issues` — чего у соседей не вышло нарисовать.
    pub(super) fn standing<'timeline>(
        &mut self,
        renderer: &mut FrameRenderer,
        scene: &Scene<'timeline>,
        (path, content): (&ClipPath, &'timeline DustContent),
        issues: &mut Vec<LayerIssue>,
    ) -> Result<Standing> {
        let (shown, frame) = (scene.now(), renderer.frame_number);
        let (plan, clock) = (content.plan(shown), content.clock(shown));
        let mut standing = Standing {
            grains: None,
            plan,
            clock,
            born: 0,
        };
        if plan.crowd == 0 {
            return Ok(standing);
        }
        let cloud = self
            .clouds
            .entry(path.clone())
            .or_insert_with(|| Cloud::new(plan));
        if cloud.plan != plan {
            // Мест стало другое число, или частицы разойдутся иначе: прежнее состояние ничего не значит.
            *cloud = Cloud::new(plan);
        }
        cloud.used = frame;
        let wanted = clock.step;
        // Записи читаем все сразу: пока видеокарта считает, их может спросить и другой поток.
        let (path, born) = content.read(wanted, shown, |history| {
            (cloud.path(history, wanted, frame), history.born_by(wanted))
        });
        let mut easel = Easel {
            renderer,
            pool: &mut self.pool,
            scene,
            content,
            issues: Vec::new(),
        };
        let place = cloud.follow(&mut easel, path, frame, self.room)?;
        issues.append(&mut easel.issues);
        cloud.shown = wanted;
        #[cfg(test)]
        {
            self.worked = self.clouds.values().map(|cloud| cloud.worked).sum();
            self.sights = self.clouds.values().map(|cloud| cloud.deck.drawn).sum();
        }
        standing.born = born;
        standing.grains = Some(place);
        Ok(standing)
    }
}

/// Отпечаток состояния, о котором ничего не известно.
const LOST: u64 = u64::MAX;

/// С чего начинается расчёт.
enum Start {
    /// С состояния, которое уже в работе: его место.
    Going(usize),
    /// Со снимка: его место.
    Snapshot(usize),
    /// С пустого места на этом шаге.
    Empty(u32),
}

/// Несколько шагов одной отправкой.
struct Leg {
    to: u32,
    print: u64,
    steps: Vec<ToldStep>,
    numbers: Vec<[f32; 4]>,
    /// Чьи силуэты им нужны, по отпечаткам.
    sights: HashMap<u64, Sight>,
    /// После них состояние стоит запомнить.
    is_landmark: bool,
    /// Номера шагов, которые ведёт физика.
    led: Vec<u32>,
}

impl Leg {
    /// Кто везёт облако и его источник на этих шагах. Чужим фигурам отводит место среди чисел.
    fn leads(&mut self, easel: &Easel<'_, '_>) -> Leads {
        let mut leads = Leads::default();
        let first = self.to - self.steps.len() as u32;
        for number in &self.led {
            let place = (number - first) as usize;
            let told = easel.content.step_at(*number, easel.scene.now());
            if let Some(ride) = &told.ride {
                leads.lead_step(ride, place * ToldStep::LINES);
            }
            if let Some(lead) = told.origin.guide().and_then(|guide| guide.lead()) {
                let step = &mut self.steps[place];
                let place = leads.lead_guide(lead, step.guide_place(), &mut self.numbers);
                step.move_guide(place);
            }
        }
        leads
    }
}

struct Path {
    start: Start,
    legs: Vec<Leg>,
}

impl Cloud {
    fn new(plan: DustPlan) -> Self {
        Self {
            plan,
            states: Vec::new(),
            snapshots: Vec::new(),
            spare: Vec::new(),
            deck: Deck::default(),
            shown: 0,
            used: 0,
            #[cfg(test)]
            worked: 0,
        }
    }

    /// Дальше этого в прошлое смотреть незачем: никто столько не живёт.
    fn oldest_that_matters(&self, wanted: u32) -> u32 {
        let life = (self.plan.longest_life.max(0.0) * STEPS_PER_SECOND as f64).ceil();
        wanted.saturating_sub((life as u32).saturating_add(1))
    }

    /// Решает, откуда и какими отправками дойти до шага `wanted`.
    fn path(&mut self, history: &History, wanted: u32, frame: u64) -> Path {
        // Снимки, сделанные до правки прошлого, больше никому не пригодятся. О шагах впереди судить рано: до них
        // записи ещё не дошли.
        let (known, stale) = self
            .snapshots
            .drain(..)
            .partition(|known| known.step > wanted || known.print == history.print(known.step));
        self.snapshots = known;
        self.spare
            .extend(stale.into_iter().map(|known: State| known.grains));

        let is_backward = wanted < self.shown && self.shown - wanted < SNAPSHOT * 2;
        let oldest = self.oldest_that_matters(wanted);
        let fits = |known: &State| {
            (oldest..=wanted).contains(&known.step)
                && known.since <= oldest
                && known.print == history.print(known.step)
        };
        // Из состояния, которое ведёт этот же кадр, ещё не рисовали: сдвигать его нельзя.
        let is_free = |known: &State| known.drawn != frame || known.step == wanted;
        let latest = |states: &[State], suits: &dyn Fn(&State) -> bool| {
            let suited = states.iter().enumerate().filter(|(_, known)| suits(known));
            suited
                .max_by_key(|(_, known)| known.step)
                .map(|(place, known)| (place, known.step))
        };
        let live = latest(&self.states, &|known| fits(known) && is_free(known));
        let saved = latest(&self.snapshots, &fits);
        let (start, from) = match (live, saved) {
            (Some((place, step)), saved) if saved.is_none_or(|(_, known)| known <= step) => {
                (Start::Going(place), step)
            }
            (_, Some((place, step))) => (Start::Snapshot(place), step),
            _ => {
                // Следующему кадру назад нужны частицы ещё старше: без запаса каждый такой кадр считался бы заново.
                let spare = if is_backward {
                    (wanted - oldest).max(SNAPSHOT)
                } else {
                    0
                };
                let from = oldest.saturating_sub(spare);
                (Start::Empty(from), from)
            }
        };
        let every = if is_backward {
            SNAPSHOT_BACKWARD
        } else {
            SNAPSHOT
        };
        Path {
            start,
            legs: self.legs(history, (from, wanted), every),
        }
    }

    /// Шаги `from..wanted`, поделённые на отправки. `every` — раз в сколько шагов нужен снимок.
    fn legs(&self, history: &History, (mut from, wanted): (u32, u32), every: u32) -> Vec<Leg> {
        let at_once = (GRAIN_STEPS / u64::from(self.plan.crowd)).max(1) as u32;
        let mut legs = Vec::new();
        while from < wanted {
            let landmark = (from / every + 1).saturating_mul(every);
            let to = wanted.min(landmark).min(from.saturating_add(at_once));
            let (steps, numbers) = history.told(from, to);
            let sights = steps.iter().flat_map(ToldStep::sights);
            let sights = sights.filter_map(|print| Some((print, history.sight(print)?)));
            legs.push(Leg {
                to,
                sights: sights.collect(),
                print: history.print(to),
                steps,
                numbers,
                is_landmark: to == landmark,
                led: history.led(from, to),
            });
            from = to;
        }
        legs
    }

    /// Проходит путь и отдаёт состояние, из которого можно рисовать этот кадр.
    fn follow(
        &mut self,
        easel: &mut Easel<'_, '_>,
        path: Path,
        frame: u64,
        room: u64,
    ) -> Result<Buffer> {
        let mut is_fresh = false;
        let passes = &mut easel.renderer.passes;
        let place = match path.start {
            Start::Going(place) => place,
            Start::Snapshot(saved) => {
                let place = self.vacant(passes, frame)?;
                let State {
                    grains,
                    step,
                    since,
                    print,
                    ..
                } = &self.snapshots[saved];
                let state = &mut self.states[place];
                state.print = LOST;
                run(
                    passes,
                    easel.pool,
                    Graph::default(),
                    Some((grains, &state.grains)),
                )?;
                (state.step, state.since, state.print) = (*step, *since, *print);
                place
            }
            Start::Empty(step) => {
                let place = self.vacant(passes, frame)?;
                let state = &mut self.states[place];
                (state.step, state.since, state.print) = (step, step, LOST);
                is_fresh = true;
                place
            }
        };
        if is_fresh && path.legs.is_empty() {
            // Ни одного шага ещё не было: буфер очищает пустая отправка.
            let grains = &self.states[place].grains;
            let nothing = (None, Leads::default());
            let graph = steps(passes, (&self.plan, grains), nothing, None, is_fresh)?;
            run(passes, easel.pool, graph, None)?;
        }
        let every = path.legs.iter().flat_map(|leg| leg.sights.keys());
        self.deck
            .expect(easel, every.collect::<HashSet<_>>().len())?;
        let mut last: Option<Submission> = None;
        for mut leg in path.legs {
            // По одной отправке за раз: между ними видеокарта успевает показать окно.
            if let Some(last) = last {
                easel.renderer.passes.gpu().wait(last, PATIENCE)?;
            }
            let sights = std::mem::take(&mut leg.sights);
            let find = |print| sights.get(&print).copied();
            let fields = self.deck.settle(easel, &mut leg.steps, find)?;
            let leads = leg.leads(easel);
            let grains = &self.states[place].grains;
            #[cfg(test)]
            {
                self.worked += leg.steps.len() as u64 * u64::from(self.plan.crowd);
            }
            let passes = &mut easel.renderer.passes;
            let work = (Some(&leg), leads);
            let graph = steps(passes, (&self.plan, grains), work, fields, is_fresh)?;
            is_fresh = false;
            let since = self.states[place].since;
            let snapshot = if leg.is_landmark {
                self.room_for_snapshot(&easel.renderer.passes, &leg, since, room)
            } else {
                None
            };
            let state = &mut self.states[place];
            // Пока отправка не удалась, состояние неизвестно: прежний отпечаток к нему не подходит.
            state.print = LOST;
            let copy = snapshot.as_ref().map(|to| (&state.grains, to));
            let passes = &easel.renderer.passes;
            last = Some(run(passes, easel.pool, graph, copy)?);
            (state.step, state.print) = (leg.to, leg.print);
            if let Some(grains) = snapshot {
                self.snapshots.push(State {
                    grains,
                    step: leg.to,
                    since,
                    print: leg.print,
                    drawn: 0,
                });
            }
        }
        let state = &mut self.states[place];
        state.drawn = frame;
        Ok(state.grains.clone())
    }

    /// Состояние, которое можно занять: ни один слой этого кадра из него не рисует.
    fn vacant(&mut self, passes: &Passes, frame: u64) -> Result<usize> {
        if let Some(place) = self.states.iter().position(|known| known.drawn != frame) {
            return Ok(place);
        }
        let grains = self.buffer(passes)?;
        self.states.push(State {
            grains,
            step: 0,
            since: 0,
            print: LOST,
            drawn: 0,
        });
        Ok(self.states.len() - 1)
    }

    fn buffer(&mut self, passes: &Passes) -> Result<Buffer> {
        if let Some(spare) = self.spare.pop() {
            return Ok(spare);
        }
        Ok(passes
            .gpu()
            .create_storage(Purpose::Simulation, self.bytes())?)
    }

    fn bytes(&self) -> u64 {
        u64::from(self.plan.crowd) * GRAIN_BYTES
    }

    /// Буфер под снимок. `None` — не нужен или негде: без снимка расчёт лишь начнётся раньше. Когда места нет,
    /// уступает самый далёкий.
    fn room_for_snapshot(
        &mut self,
        passes: &Passes,
        leg: &Leg,
        since: u32,
        room: u64,
    ) -> Option<Buffer> {
        let same = |known: &State| known.step == leg.to && known.print == leg.print;
        if let Some(place) = self.snapshots.iter().position(same) {
            if self.snapshots[place].since <= since {
                return None;
            }
            // Прежний начат позже, и рождённых раньше в нём нет.
            return Some(self.snapshots.swap_remove(place).grains);
        }
        let most = usize::try_from(room / self.bytes()).unwrap_or(usize::MAX);
        while !self.snapshots.is_empty() && self.snapshots.len() >= most {
            let away = |at: &usize| self.snapshots[*at].step.abs_diff(leg.to);
            let farthest = (0..self.snapshots.len()).max_by_key(away)?;
            self.spare.push(self.snapshots.swap_remove(farthest).grains);
        }
        if most == 0 {
            return None;
        }
        match self.buffer(passes) {
            Ok(buffer) => Some(buffer),
            Err(_) => {
                // Видеопамять кончилась. Снимки — самое ненужное, что здесь есть.
                self.snapshots.clear();
                self.spare.clear();
                None
            }
        }
    }
}

/// Отправка с шагами `leg` для частиц `grains`. Без шагов она только очищает место.
fn steps(
    passes: &mut Passes,
    (plan, grains): (&DustPlan, &Buffer),
    (leg, leads): (Option<&Leg>, Leads),
    fields: Option<Shown<'_>>,
    is_fresh: bool,
) -> Result<Graph> {
    let pipeline = passes.dust_steps()?;
    // Пустых буферов не бывает: без шагов шейдер в них не заглянет.
    let nothing = (vec![ToldStep::default()], vec![[0.0_f32; 4]]);
    let (steps, numbers) = leg.map_or((&nothing.0, &nothing.1), |leg| (&leg.steps, &leg.numbers));
    let count = leg.map_or(0, |leg| leg.steps.len() as u32);
    let mut order = [
        plan.crowd,
        count,
        plan.seed,
        u32::from(is_fresh),
        0,
        0,
        0,
        0,
    ];
    let gpu = passes.gpu().clone();
    let fields = match fields {
        Some(Shown { buffer, grid }) => {
            let PixelSize { width, height } = grid.size;
            order[4..].copy_from_slice(&[
                width,
                height,
                grid.words(),
                (grid.cell as f32).to_bits(),
            ]);
            buffer.clone()
        }
        None => gpu.create_geometry(&[&[0; 16]])?,
    };
    let mut graph = Graph::default();
    let steps = gpu.create_geometry(&[bytemuck::cast_slice(steps)])?;
    let numbers = gpu.create_geometry(&[bytemuck::cast_slice(numbers)])?;
    leads.run(passes, &mut graph, &numbers, Some(&steps))?;
    graph.compute(Compute {
        label: "Particle steps".to_owned(),
        pipeline,
        inputs: Vec::new(),
        buffers: vec![steps, numbers, grains.clone(), fields],
        parameters: bytemuck::cast_slice(&order).to_vec(),
        groups: [plan.crowd.div_ceil(GROUP), 1, 1],
    });
    graph.hold(grains);
    Ok(graph)
}

/// Отправляет шаги видеокарте, а следом — копию состояния.
fn run(
    passes: &Passes,
    pool: &mut CanvasPool,
    graph: Graph,
    copy: Option<(&Buffer, &Buffer)>,
) -> Result<Submission> {
    let mut copied = Ok(());
    let report = graph.run(passes.gpu(), pool, |recorder| {
        if let Some((from, to)) = copy {
            copied = recorder.copy_buffer(from, to);
        }
    })?;
    copied?;
    Ok(report.submission)
}
