//! Как двигалась камера. Каждый кадр сравнивается не с соседним, а с запомненным: ошибки соседних
//! кадров копились бы, и «штатив» медленно уплывал бы.
use super::grid::{Bends, COLUMNS, ROWS, node};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::PixelSize,
    tracking::{
        eye::{Area, Eye, Memory, Pyramid, Reach},
        motion::{Agreement, Motion, Pair, Whose, agree},
        surface::lean_of_camera,
    },
};
use gpu::{Gpu, Texture};
use std::collections::VecDeque;

// Числа ниже — свойства зрения, а не вкус: их намерили на роликах, и другие только портят ответ.
// Человек выбирает то, что видно на экране: силу и приближение.

/// Хуже этого узор уже не тот, что запомнен.
const LEAST_LIKENESS: f32 = 0.8;
/// То же, когда мешает зерно: у одного и того же места оно каждый раз своё.
const LEAST_IN_GRAIN: f32 = 0.5;
/// На столько точка вправе разойтись с общим движением, в ширинах картинки. Допуск широкий: наклон
/// камеры перекашивает фон, а прохожий едет как одно целое. При узком согласных точек на прохожем
/// оказалось бы больше, хотя фон занимает почти весь кадр.
const TOLERANCE: f64 = 0.009;
/// Дальше этого — уже не изгиб кадра, а кто-то, кто идёт сам по себе.
const LOOSE: f64 = 0.02;
/// Точка, которая так расходится с соседями, на изгиб не влияет.
const ODD: f64 = 0.004;
/// Кто разошёлся с наклонённым фоном на столько, в ширинах картинки, тот едет сам по себе. Наклон уже
/// учтён, поэтому допуск вдвое уже общего.
const OWN_WAY: f64 = 0.0045;
/// Выше этого точке верят без оговорок.
const SURE: f64 = 0.8;
/// Точке, которая поехала сама по себе, верят вдвое меньше, а прощают её постепенно: прохожий, который
/// на миг замер, фоном не стал.
const PENALTY: f64 = 0.5;
const REWARD: f64 = 1.1;
const LEAST_TRUST: f64 = 0.05;
/// Ближе этого, в ширинах кадра, соседняя точка почти наверняка на том же предмете.
const NEIGHBOR: f64 = 0.04;
/// Меньше точек о движении всего кадра ничего не говорят.
const LEAST_POINTS: usize = 12;
/// Такая доля запомненных точек должна ехать вместе, чтобы это была камера.
const LEAST_SHARE: f64 = 0.12;
/// Когда вместе едет меньше, запоминаем кадр заново.
const FRESH_SHARE: f64 = 0.55;
/// И когда картинка стала крупнее или мельче во столько раз.
const FRESH_GROWTH: f64 = 1.18;
/// Столько кадров подряд ждём, пока пройдёт смаз или вспышка. Дальше ищем другую сцену.
const PATIENCE: usize = 8;
/// Насколько далеко узел слушает точки, в шагах сетки.
const REACH: f64 = 1.1;
/// Сколько точек нужно, чтобы наполовину поверить изгибу узла.
const DOUBT: f64 = 1.5;

/// Где стояла камера в одном кадре.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Pose {
    pub(super) from: MediaTime,
    /// Кадры одной сцены связаны движением, а между сценами его нет.
    pub(super) scene: u32,
    /// Точка начала сцены → точка этого кадра. Единица — ширина картинки, ноль — середина.
    pub(super) motion: Motion,
    /// Насколько каждое место ушло от этого движения.
    pub(super) bends: Bends,
    /// `false` — кадр не узнали, и его место угадано по соседним.
    pub(super) is_sure: bool,
}

/// Кадр, с которым сравнивают следующие.
struct Key {
    memory: Memory,
    /// Сколько в нём приметных точек.
    points: usize,
    /// Насколько верить каждой: кто ехал сам по себе, тот не фон.
    trust: Vec<f64>,
    /// Начало сцены → этот кадр, в пикселях.
    motion: Motion,
    bends: Bends,
    /// Узнавали ли его хоть раз: значит, запомнен удачно.
    is_proven: bool,
}

/// Насколько одно место кадра разошлось с общим движением, в ширинах картинки.
struct Away {
    at: [f64; 2],
    bend: [f64; 2],
    trust: f64,
}

/// Что удалось узнать о кадре.
struct Look {
    /// Запомненный кадр → этот, в пикселях.
    motion: Motion,
    bends: Bends,
    /// Какая доля запомненных точек едет вместе.
    share: f64,
    /// Как после этого кадра верить каждой точке.
    trust: Vec<f64>,
    /// Где в этом кадре точки, о которых уже что-то известно, и насколько им верить.
    seen: Vec<([f64; 2], f64)>,
}

pub(super) struct Watcher {
    eye: Eye,
    size: [f64; 2],
    key: Option<Key>,
    scene: u32,
    /// Запомненный кадр → последний узнанный, и на сколько он сдвинулся за кадр.
    last: Motion,
    step: Motion,
    /// Кадры, которых не узнали: может, это смаз, а может, другая сцена.
    waiting: VecDeque<(MediaTime, Pyramid)>,
    poses: Vec<Pose>,
}

impl Watcher {
    pub(super) fn new(gpu: Gpu, size: PixelSize) -> Result<Self> {
        Ok(Self {
            eye: Eye::new(gpu, [size.width, size.height])?,
            size: [f64::from(size.width), f64::from(size.height)],
            key: None,
            scene: 0,
            last: Motion::STILL,
            step: Motion::STILL,
            waiting: VecDeque::new(),
            poses: Vec::new(),
        })
    }

    pub(super) fn see(&mut self, from: MediaTime, picture: &Texture) -> Result<()> {
        let pyramid = self.eye.look(picture)?;
        self.consider(from, pyramid)
    }

    /// Все кадры по порядку.
    pub(super) fn finish(mut self) -> Result<Vec<Pose>> {
        while !self.waiting.is_empty() {
            self.explain_first()?;
        }
        self.doubt_lone_frame();
        guess_unsure(&mut self.poses);
        Ok(self.poses)
    }

    fn consider(&mut self, from: MediaTime, pyramid: Pyramid) -> Result<()> {
        if self.key.is_none() {
            return self.open_scene(from, pyramid);
        }
        let Some(look) = self.recognize(&pyramid)? else {
            self.waiting.push_back((from, pyramid));
            if self.waiting.len() > PATIENCE {
                self.explain_first()?;
            }
            return Ok(());
        };
        // Кадры, которых не узнали раньше, оказались той же сценой.
        for (from, _) in std::mem::take(&mut self.waiting) {
            self.poses.push(self.unsure(from));
        }
        let Some(key) = &self.key else {
            return Ok(());
        };
        let motion = key.motion.then(&look.motion);
        let mut bends = key.bends;
        for (whole, own) in bends.iter_mut().flatten().zip(look.bends.iter().flatten()) {
            *whole += own;
        }
        self.poses.push(Pose {
            from,
            scene: self.scene,
            motion: self.centred(&motion),
            bends,
            is_sure: true,
        });
        if let Some(back) = self.last.back() {
            self.step = back.then(&look.motion);
        }
        self.last = look.motion;
        if let Some(key) = &mut self.key {
            key.trust = look.trust;
            key.is_proven = true;
        }
        let growth = look.motion.scale();
        let is_worn =
            look.share < FRESH_SHARE || !(1.0 / FRESH_GROWTH..=FRESH_GROWTH).contains(&growth);
        if is_worn {
            self.memorize(pyramid, motion, bends, &look.seen)?;
        }
        Ok(())
    }

    /// Кадр нынешней сцены, о котором ничего не известно. Его место потом угадают по соседним.
    fn unsure(&self, from: MediaTime) -> Pose {
        Pose {
            from,
            scene: self.scene,
            motion: Motion::STILL,
            bends: [[0.0; 2]; COLUMNS * ROWS],
            is_sure: false,
        }
    }

    /// Решает, что делать с кадром, который ждёт дольше всех. Если он узнаёт следующий за собой, с него
    /// началась другая сцена. Если нет, на нём не видно ничего: темнота, голая стена или сплошной
    /// смаз. Зерно тоже похоже на узор, но в следующем кадре оно уже другое. Такой кадр остаётся в
    /// прежней сцене, и её ещё можно узнать, когда свет вернётся.
    fn explain_first(&mut self) -> Result<()> {
        let Some((from, pyramid)) = self.waiting.pop_front() else {
            return Ok(());
        };
        let (key, last, step) = (self.key.take(), self.last, self.step);
        self.step = Motion::STILL;
        self.memorize(pyramid, Motion::STILL, [[0.0; 2]; COLUMNS * ROWS], &[])?;
        let next = self.waiting.pop_front();
        let is_seen_again = match &next {
            Some((_, next)) => self.recognize(next)?.is_some(),
            None => false,
        };
        if let Some(next) = next {
            self.waiting.push_front(next);
        }
        if !is_seen_again {
            (self.key, self.last, self.step) = (key, last, step);
            self.poses.push(self.unsure(from));
            return Ok(());
        }
        let opened = std::mem::replace(&mut self.key, key);
        self.doubt_lone_frame();
        self.key = opened;
        self.begin(from);
        for (from, pyramid) in std::mem::take(&mut self.waiting) {
            self.consider(from, pyramid)?;
        }
        Ok(())
    }

    /// Первый кадр сцены, которого ни разу не узнали в следующих, ничего не доказал: на нём тоже могло
    /// быть одно зерно. Ролик из единственного кадра — не тот случай.
    fn doubt_lone_frame(&mut self) {
        if self.poses.len() < 2 {
            return;
        }
        let scene = self.scene;
        let own = self.poses.iter_mut().rev();
        let own = own.take_while(|pose| pose.scene == scene);
        let mut sure: Vec<&mut Pose> = own.filter(|pose| pose.is_sure).collect();
        if let [lone] = sure.as_mut_slice() {
            lone.is_sure = false;
        }
    }

    fn open_scene(&mut self, from: MediaTime, pyramid: Pyramid) -> Result<()> {
        self.step = Motion::STILL;
        self.memorize(pyramid, Motion::STILL, [[0.0; 2]; COLUMNS * ROWS], &[])?;
        self.begin(from);
        Ok(())
    }

    /// Первый кадр новой сцены.
    fn begin(&mut self, from: MediaTime) {
        self.scene += 1;
        self.poses.push(Pose {
            is_sure: true,
            ..self.unsure(from)
        });
    }

    /// `seen` — точки этого же кадра, которым уже есть вера или неверие.
    fn memorize(
        &mut self,
        pyramid: Pyramid,
        motion: Motion,
        bends: Bends,
        seen: &[([f64; 2], f64)],
    ) -> Result<()> {
        let whole = self.whole();
        let memory = self.eye.memorize(pyramid, &whole, Reach::Whole)?;
        self.last = Motion::STILL;
        self.key = Some(Key {
            points: memory.places.iter().flatten().count(),
            trust: self.trust_from(&memory, seen),
            memory,
            motion,
            bends,
            is_proven: false,
        });
        Ok(())
    }

    /// Весь кадр.
    fn whole(&self) -> Area {
        let [width, height] = self.size;
        Area {
            center: [width / 2.0, height / 2.0],
            across: [width / 2.0, 0.0],
            down: [0.0, height / 2.0],
        }
    }

    fn trust_from(&self, memory: &Memory, seen: &[([f64; 2], f64)]) -> Vec<f64> {
        let reach = self.size[0] * NEIGHBOR;
        let places = memory.places.iter();
        places
            .map(|place| place.map_or(1.0, |place| inherited(place, seen, reach)))
            .collect()
    }

    /// Узнаёт кадр, а если не вышло, смотрит на запомненный всё терпимее к зерну, пока не узнает.
    fn recognize(&mut self, pyramid: &Pyramid) -> Result<Option<Look>> {
        loop {
            if let Some(look) = self.recognize_as_is(pyramid)? {
                return Ok(Some(look));
            }
            // Кадр, который уже узнавали, виден хорошо: дело в смазе или в другой сцене.
            let whole = self.whole();
            let Some(key) = self.key.as_mut().filter(|key| !key.is_proven) else {
                return Ok(None);
            };
            if !self
                .eye
                .look_past_grain(&mut key.memory, &whole, Reach::Whole)?
            {
                return Ok(None);
            }
            key.points = key.memory.places.iter().flatten().count();
            key.trust = vec![1.0; key.memory.places.len()];
        }
    }

    /// Узнаёт в кадре запомненный. `None` — общего движения не видно.
    fn recognize_as_is(&self, pyramid: &Pyramid) -> Result<Option<Look>> {
        let Some(key) = self.key.as_ref().filter(|key| key.points >= LEAST_POINTS) else {
            return Ok(None);
        };
        // Сначала ждём, что камера движется как двигалась, потом — что она встала.
        for expected in [self.last.then(&self.step), self.last] {
            let look = self.look_from(key, pyramid, &expected)?;
            if look.is_some() {
                return Ok(look);
            }
        }
        Ok(None)
    }

    fn look_from(&self, key: &Key, pyramid: &Pyramid, expected: &Motion) -> Result<Option<Look>> {
        let [width, height] = self.size;
        let side = width.min(height);
        let found = self
            .eye
            .find(&key.memory, pyramid, &expected.projection(), side)?;
        let least = if key.memory.sight().forgives_grain {
            LEAST_IN_GRAIN
        } else {
            LEAST_LIKENESS
        };
        let places = key.memory.places.iter().zip(found);
        let (numbers, pairs): (Vec<usize>, Vec<Pair>) = places
            .enumerate()
            .filter_map(|(number, (before, found))| {
                let is_known = found.is_inside && found.likeness >= least;
                let pair = before.filter(|_| is_known).map(|before| Pair {
                    before,
                    after: found.at,
                })?;
                Some((number, pair))
            })
            .unzip();
        let known: Vec<f64> = numbers.iter().map(|number| key.trust[*number]).collect();
        let camera = Whose::Camera {
            trust: &known,
            size: self.size,
        };
        let Some(agreement) = agree(&pairs, expected, TOLERANCE * width, camera) else {
            return Ok(None);
        };
        let agreed = agreement.agreed.len();
        let share = agreed as f64 / key.points as f64;
        if agreed < LEAST_POINTS || share < LEAST_SHARE {
            return Ok(None);
        }
        let motion = agreement.motion;
        let mut trust = key.trust.clone();
        let is_background = self.background(&pairs, &known, &agreement);
        for (number, is_background) in numbers.iter().zip(is_background) {
            let change = if is_background { REWARD } else { PENALTY };
            trust[*number] = (trust[*number] * change).clamp(LEAST_TRUST, 1.0);
        }
        let seen = numbers.iter().zip(&pairs);
        let seen = seen
            .map(|(number, pair)| (pair.after, trust[*number]))
            .collect();
        let heard: Vec<f64> = numbers.iter().map(|number| trust[*number]).collect();
        Ok(Some(Look {
            trust,
            seen,
            bends: self.bends_of(&pairs, &heard, &motion),
            motion,
            share,
        }))
    }

    /// Какие точки едут вместе с фоном, а какие сами по себе. `trust` — насколько каждой верили до
    /// этого кадра.
    fn background(&self, pairs: &[Pair], trust: &[f64], agreement: &Agreement) -> Vec<bool> {
        let mut is_agreed = vec![false; pairs.len()];
        for number in &agreement.agreed {
            is_agreed[*number] = true;
        }
        // Когда камера наклоняется, края неподвижного фона расходятся с общим движением не хуже
        // прохожих. Наклон ищут по точкам, в которых сомнений нет.
        let trusted: Vec<Pair> = pairs
            .iter()
            .zip(trust.iter().zip(&is_agreed))
            .filter(|(_, (trust, is_agreed))| **trust > SURE || **is_agreed)
            .map(|(pair, _)| *pair)
            .collect();
        let own_way = OWN_WAY * self.size[0];
        let Some(lean) = lean_of_camera(&trusted, &agreement.motion, self.size, own_way) else {
            return is_agreed;
        };
        let stays = |pair: &Pair| {
            let there = lean.apply(pair.before);
            there.is_some_and(|[x, y]| (x - pair.after[0]).hypot(y - pair.after[1]) < own_way)
        };
        pairs.iter().map(stays).collect()
    }

    /// Насколько каждое место кадра расходится с общим движением: ближнее едет быстрее дальнего, а
    /// матрица, которая читается построчно, косит картинку. Прохожих слушают по доверию: за ними фон
    /// гнуться не должен.
    fn bends_of(&self, pairs: &[Pair], trust: &[f64], motion: &Motion) -> Bends {
        let [width, height] = self.size;
        let aspect = height / width;
        let away: Vec<Away> = pairs
            .iter()
            .zip(trust)
            .filter_map(|(pair, trust)| {
                let still = motion.apply(pair.before);
                let bend = [0, 1].map(|axis| (pair.after[axis] - still[axis]) / width);
                let at = [
                    pair.after[0] / width - 0.5,
                    (pair.after[1] - height / 2.0) / width,
                ];
                (bend[0].hypot(bend[1]) < LOOSE).then_some(Away {
                    at,
                    bend,
                    trust: *trust,
                })
            })
            .collect();
        let fitted = |away: &[Away]| -> Bends {
            let spread = REACH / (COLUMNS - 1) as f64;
            std::array::from_fn(|number| {
                let [x, y] = node(number, aspect);
                let (mut sum, mut whole) = ([0.0; 2], DOUBT);
                for Away { at, bend, trust } in away {
                    let far = (at[0] - x).hypot(at[1] - y) / spread;
                    let weight = (-0.5 * far * far).exp() * trust;
                    whole += weight;
                    sum[0] += bend[0] * weight;
                    sum[1] += bend[1] * weight;
                }
                sum.map(|sum| (sum / whole) as f32)
            })
        };
        let rough = fitted(&away);
        let calm: Vec<_> = away
            .into_iter()
            .filter(|Away { at, bend, .. }| {
                let near = super::grid::bend_at(&rough, aspect, *at);
                (bend[0] - near[0]).hypot(bend[1] - near[1]) < ODD
            })
            .collect();
        fitted(&calm)
    }

    /// Движение из пикселей в ширины картинки, с отсчётом от её середины.
    fn centred(&self, motion: &Motion) -> Motion {
        let [width, height] = self.size;
        let middle = [width / 2.0, height / 2.0];
        let moved = motion.apply(middle);
        Motion::from_parts(
            motion.scale(),
            motion.rotation_degrees().to_radians(),
            [0, 1].map(|axis| (moved[axis] - middle[axis]) / width),
        )
    }
}

/// Вера новой точки: такая же, как у ближайшей прежней. Человек, который мешал раньше, мешает и теперь.
fn inherited(place: [f64; 2], seen: &[([f64; 2], f64)], reach: f64) -> f64 {
    let away = |other: &[f64; 2]| (other[0] - place[0]).hypot(other[1] - place[1]);
    let nearest = seen
        .iter()
        .min_by(|(one, _), (other, _)| away(one).total_cmp(&away(other)));
    nearest
        .filter(|(other, _)| away(other) < reach)
        .map_or(1.0, |(_, trust)| *trust)
}

/// Кадрам, которых не узнали, достаётся место между соседними, а в начале и в конце сцены — место
/// крайнего узнанного: камера там просто стоит.
fn guess_unsure(poses: &mut [Pose]) {
    for scene in poses.chunk_by_mut(|a, b| a.scene == b.scene) {
        let sure: Vec<usize> = (0..scene.len())
            .filter(|number| scene[*number].is_sure)
            .collect();
        for number in 0..scene.len() {
            if scene[number].is_sure {
                continue;
            }
            let next = sure.partition_point(|sure| *sure < number);
            let before = next.checked_sub(1).map(|place| sure[place]);
            let (before, after) = match (before, sure.get(next).copied()) {
                (Some(before), Some(after)) => (before, after),
                (Some(only), None) | (None, Some(only)) => (only, only),
                (None, None) => break,
            };
            let share = match after - before {
                0 => 0.0,
                length => (number - before) as f64 / length as f64,
            };
            let motion = scene[before].motion.towards(&scene[after].motion, share);
            let (from, to) = (scene[before].bends, scene[after].bends);
            let ends = from.iter().flatten().zip(to.iter().flatten());
            let pose = &mut scene[number];
            pose.motion = motion;
            for (own, (from, to)) in pose.bends.iter_mut().flatten().zip(ends) {
                *own = from + (to - from) * share as f32;
            }
        }
    }
}
