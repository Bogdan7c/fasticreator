//! Как двигалась камера. Каждый кадр сравнивается не с соседним, а с запомненным: ошибки соседних
//! кадров копились бы, и «штатив» медленно уплывал бы.
use super::grid::{Bends, COLUMNS, ROWS, node};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::PixelSize,
    tracking::{
        eye::{Area, Eye, Memory, Pyramid, Reach},
        motion::{Motion, Pair, agree},
    },
};
use gpu::{Gpu, Texture};

/// Хуже этого узор уже не тот, что запомнен.
const LEAST_LIKENESS: f32 = 0.8;
/// На столько точка вправе разойтись с общим движением, в ширинах картинки. Допуск широкий: наклон
/// камеры перекашивает фон, а прохожий едет как одно целое. При узком согласных точек на прохожем
/// оказалось бы больше, хотя фон занимает почти весь кадр.
const TOLERANCE: f64 = 0.009;
/// Дальше этого — уже не изгиб кадра, а кто-то, кто идёт сам по себе.
const LOOSE: f64 = 0.02;
/// Точка, которая так расходится с соседями, на изгиб не влияет.
const ODD: f64 = 0.004;
/// Меньше точек о движении всего кадра ничего не говорят.
const LEAST_POINTS: usize = 12;
/// Такая доля запомненных точек должна ехать вместе, чтобы это была камера.
const LEAST_SHARE: f64 = 0.12;
/// Когда вместе едет меньше, запоминаем кадр заново.
const FRESH_SHARE: f64 = 0.55;
/// И когда картинка стала крупнее или мельче во столько раз.
const FRESH_GROWTH: f64 = 1.18;
/// Столько кадров подряд ждём, пока пройдёт смаз или вспышка. Дальше это другая сцена.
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
    /// Начало сцены → этот кадр, в пикселях.
    motion: Motion,
    bends: Bends,
}

/// Что удалось узнать о кадре.
struct Look {
    /// Запомненный кадр → этот, в пикселях.
    motion: Motion,
    bends: Bends,
    /// Какая доля запомненных точек едет вместе.
    share: f64,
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
    waiting: Vec<(MediaTime, Pyramid)>,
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
            waiting: Vec::new(),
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
            self.start_scene()?;
        }
        guess_unsure(&mut self.poses);
        Ok(self.poses)
    }

    fn consider(&mut self, from: MediaTime, pyramid: Pyramid) -> Result<()> {
        if self.key.is_none() {
            return self.open_scene(from, pyramid);
        }
        let Some(look) = self.recognize(&pyramid)? else {
            self.waiting.push((from, pyramid));
            if self.waiting.len() > PATIENCE {
                self.start_scene()?;
            }
            return Ok(());
        };
        let Some(key) = &self.key else {
            return Ok(());
        };
        // Кадры, которых не узнали раньше, оказались той же сценой.
        for (from, _) in self.waiting.drain(..) {
            self.poses.push(Pose {
                from,
                scene: self.scene,
                motion: Motion::STILL,
                bends: [[0.0; 2]; COLUMNS * ROWS],
                is_sure: false,
            });
        }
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
        let growth = look.motion.scale();
        let is_worn =
            look.share < FRESH_SHARE || !(1.0 / FRESH_GROWTH..=FRESH_GROWTH).contains(&growth);
        if is_worn {
            self.memorize(pyramid, motion, bends)?;
        }
        Ok(())
    }

    /// Тех кадров, что ждали, прежняя сцена не объяснила: первый из них начинает новую.
    fn start_scene(&mut self) -> Result<()> {
        let mut waiting = std::mem::take(&mut self.waiting).into_iter();
        self.key = None;
        // Каждый раз кадров становится меньше хотя бы на один, поэтому работа кончится.
        if let Some((from, pyramid)) = waiting.next() {
            self.open_scene(from, pyramid)?;
        }
        for (from, pyramid) in waiting {
            self.consider(from, pyramid)?;
        }
        Ok(())
    }

    fn open_scene(&mut self, from: MediaTime, pyramid: Pyramid) -> Result<()> {
        self.scene += 1;
        self.step = Motion::STILL;
        let bends = [[0.0; 2]; COLUMNS * ROWS];
        self.poses.push(Pose {
            from,
            scene: self.scene,
            motion: Motion::STILL,
            bends,
            is_sure: true,
        });
        self.memorize(pyramid, Motion::STILL, bends)
    }

    fn memorize(&mut self, pyramid: Pyramid, motion: Motion, bends: Bends) -> Result<()> {
        let [width, height] = self.size;
        let whole = Area {
            center: [width / 2.0, height / 2.0],
            across: [width / 2.0, 0.0],
            down: [0.0, height / 2.0],
        };
        let memory = self.eye.memorize(pyramid, &whole, Reach::Whole)?;
        self.last = Motion::STILL;
        self.key = Some(Key {
            points: memory.places.iter().flatten().count(),
            memory,
            motion,
            bends,
        });
        Ok(())
    }

    /// Узнаёт в кадре запомненный. `None` — общего движения не видно.
    fn recognize(&self, pyramid: &Pyramid) -> Result<Option<Look>> {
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
        let places = key.memory.places.iter().zip(found);
        let pairs: Vec<Pair> = places
            .filter_map(|(before, found)| {
                let is_known = found.is_inside && found.likeness >= LEAST_LIKENESS;
                before.filter(|_| is_known).map(|before| Pair {
                    before,
                    after: found.at,
                })
            })
            .collect();
        let Some(agreement) = agree(&pairs, expected, TOLERANCE * width) else {
            return Ok(None);
        };
        let agreed = agreement.agreed.len();
        let share = agreed as f64 / key.points as f64;
        if agreed < LEAST_POINTS || share < LEAST_SHARE {
            return Ok(None);
        }
        let motion = agreement.motion;
        Ok(Some(Look {
            bends: self.bends_of(&pairs, &motion),
            motion,
            share,
        }))
    }

    /// Насколько каждое место кадра расходится с общим движением: ближнее едет быстрее дальнего, а
    /// матрица, которая читается построчно, косит картинку.
    fn bends_of(&self, pairs: &[Pair], motion: &Motion) -> Bends {
        let [width, height] = self.size;
        let aspect = height / width;
        let away: Vec<([f64; 2], [f64; 2])> = pairs
            .iter()
            .filter_map(|pair| {
                let still = motion.apply(pair.before);
                let bend = [0, 1].map(|axis| (pair.after[axis] - still[axis]) / width);
                let at = [
                    pair.after[0] / width - 0.5,
                    (pair.after[1] - height / 2.0) / width,
                ];
                (bend[0].hypot(bend[1]) < LOOSE).then_some((at, bend))
            })
            .collect();
        let fitted = |away: &[([f64; 2], [f64; 2])]| -> Bends {
            let spread = REACH / (COLUMNS - 1) as f64;
            std::array::from_fn(|number| {
                let [x, y] = node(number, aspect);
                let (mut sum, mut whole) = ([0.0; 2], DOUBT);
                for (at, bend) in away {
                    let far = (at[0] - x).hypot(at[1] - y) / spread;
                    let weight = (-0.5 * far * far).exp();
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
            .filter(|(at, bend)| {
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

/// Кадрам, которых не узнали, достаётся место между соседними.
fn guess_unsure(poses: &mut [Pose]) {
    let mut start = 0;
    while let Some(first) = poses[start..].iter().position(|pose| !pose.is_sure) {
        let first = start + first;
        let last = poses[first..].iter().position(|pose| pose.is_sure);
        // Неузнанные кадры записаны только тогда, когда за ними нашёлся узнанный.
        let (Some(before), Some(length)) = (first.checked_sub(1), last) else {
            return;
        };
        let after = first + length;
        let (from, to) = (poses[before].clone(), poses[after].clone());
        for (number, pose) in poses[first..after].iter_mut().enumerate() {
            let share = (number + 1) as f64 / (length + 1) as f64;
            pose.motion = from.motion.towards(&to.motion, share);
            let ends = from.bends.iter().flatten().zip(to.bends.iter().flatten());
            for (own, (from, to)) in pose.bends.iter_mut().flatten().zip(ends) {
                *own = from + (to - from) * share as f32;
            }
        }
        start = after;
    }
}
