//! Плавный путь камеры. Для каждого кадра ищется среднее место соседних: рука дрожит в обе стороны,
//! и среднее стоит спокойно. Чем шире окно соседей, тем плавнее, но тем сильнее надо приблизить
//! картинку, чтобы не показались края.
//!
//! Предел приближения — это коридор вокруг снятого пути. Просто обрезать путь по стенке нельзя: вдоль
//! неё он повторил бы всю дрожь. Поэтому его много раз понемногу сглаживают и возвращают в коридор, и
//! он ложится в нём, как натянутая нить.
use super::{
    RimFrame, Steadied, SteadyFrame,
    grid::{Bends, COLUMNS, MOST_BEND, ROWS},
    reach::Reach,
    watch::Pose,
};
use crate::{
    error::{EngineError, Result},
    tracking::motion::Motion,
};
use std::sync::Arc;

/// Во сколько раз сужается окно за одну попытку, и сколько их. Там, где коридор тесен, широкое окно
/// всё равно не поместится.
const NARROWING: f64 = 0.7;
const ATTEMPTS: usize = 12;
/// За столько секунд окно меняет ширину: иначе было бы видно, где стабилизация ослабла.
const EASE: f64 = 0.5;
/// Сколько раз путь сглаживают и возвращают в коридор, и каким окном, в кадрах.
const ROUNDS: usize = 24;
const ROUND_WINDOW: f64 = 1.6;
/// Коридор уже настоящего предела: последнее сглаживание выводит путь за стенку, и срезать его там
/// значило бы вернуть рывок.
const CORRIDOR: f64 = 0.92;
/// Дальше стольких ширин окна соседи уже ничего не весят.
const REACH: f64 = 2.5;
/// Окно для изгибов, в секундах. Дрожат они быстро, а медленное изменение — это сама съёмка.
const BEND_WINDOW: f64 = 0.3;
/// Окно вместо штатива, когда камера ушла слишком далеко.
const INSTEAD_OF_TRIPOD: f64 = 2.0;
/// Запас приближения: край кадра не должен показаться из-за округления.
const SPARE: f64 = 1.002;
/// Через столько посчитанных кадров спрашивают, нужен ли путь ещё. Не настройка: это доли миллисекунды.
const ASKS_EVERY: usize = 256;
/// Сколько раз делим пополам, подбирая силу поправки.
const HALVINGS: usize = 12;

/// Чего хотят от камеры.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hold {
    /// Едет плавно. Окно соседей в секундах.
    Smooth { window: f64 },
    /// Стоит на месте.
    Tripod,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SteadyWish {
    pub hold: Hold,
    /// Во сколько раз самое большее приблизить картинку.
    pub most_zoom: f64,
}

/// Движение числами, которые можно усреднять: сдвиг середины, поворот и логарифм роста.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Lean([f64; 4]);

impl Lean {
    fn of(motion: &Motion) -> Self {
        let [x, y] = motion.apply([0.0, 0.0]);
        let angle = motion.rotation_degrees().to_radians();
        Self([x, y, angle, motion.scale().max(f64::EPSILON).ln()])
    }

    fn motion(self) -> Motion {
        let [x, y, angle, growth] = self.0;
        Motion::from_parts(growth.exp(), angle, [x, y])
    }

    fn zip(self, other: Self, join: impl Fn(f64, f64) -> f64) -> Self {
        Self(std::array::from_fn(|part| {
            join(self.0[part], other.0[part])
        }))
    }

    fn times(self, share: f64) -> Self {
        Self(self.0.map(|part| part * share))
    }
}

/// Кадры одной сцены.
struct Scene<'a> {
    poses: &'a [Pose],
    bends: &'a [Bends],
    /// Чем каждый кадр продолжается за своим краем. Простор скачет от кадра к кадру вместе с дрожью
    /// камеры, и сглаживать его нельзя: в самой сцене он стоит на месте.
    edges: &'a [Option<Edge>],
    aspect: f64,
}

/// Путь, при котором края закрывает одно приближение.
#[cfg(test)]
pub(super) fn solve(poses: &[Pose], aspect: f64, wish: &SteadyWish) -> Steadied {
    let edges = vec![None; poses.len()];
    let solved = solve_with_edges(poses, &edges, aspect, wish, &mut || true);
    solved.expect("останавливать некому")
}

/// Спрашивает, нужен ли путь ещё. На часовом ролике кадров сотни тысяч, и бросать счёт приходится посередине.
struct Patience<'a> {
    is_wanted: &'a mut dyn FnMut() -> bool,
    done: usize,
}

impl Patience<'_> {
    /// Сделан ещё кадр. Ошибка — путь больше не нужен.
    fn step(&mut self) -> Result<()> {
        self.done += 1;
        if self.done.is_multiple_of(ASKS_EVERY) && !(self.is_wanted)() {
            return Err(EngineError::Cancelled);
        }
        Ok(())
    }

    /// Считает для каждого кадра.
    fn each<T>(&mut self, count: usize, mut made: impl FnMut(usize) -> T) -> Result<Vec<T>> {
        let frames = (0..count).map(|frame| {
            self.step()?;
            Ok(made(frame))
        });
        frames.collect()
    }
}

/// Чем продолжается кадр за своим краем, и насколько далеко.
#[derive(Clone, Debug)]
pub(super) struct Edge {
    pub(super) rim: RimFrame,
    pub(super) reach: Reach,
}

/// Путь по достроенным краям. `edges` стоят по одному на кадр.
pub(super) fn solve_with_edges(
    poses: &[Pose],
    edges: &[Option<Edge>],
    aspect: f64,
    wish: &SteadyWish,
    is_wanted: &mut dyn FnMut() -> bool,
) -> Result<Steadied> {
    let mut patience = Patience { is_wanted, done: 0 };
    let most_zoom = wish.most_zoom.max(1.0);
    let bends = calm_bends(poses, &mut patience)?;
    let mut turns = Vec::with_capacity(poses.len());
    let mut hold_zoom = None;
    for poses in poses.chunk_by(|a, b| a.scene == b.scene) {
        let own = turns.len()..turns.len() + poses.len();
        let scene = Scene {
            poses,
            bends: &bends[own.clone()],
            edges: &edges[own],
            aspect,
        };
        let window = match wish.hold {
            Hold::Smooth { window } => window.max(0.0),
            Hold::Tripod => {
                let (still, needed) = scene.still(&mut patience)?;
                if needed <= most_zoom {
                    turns.extend(still);
                    continue;
                }
                let most: f64 = hold_zoom.unwrap_or(1.0);
                hold_zoom = Some(most.max(needed));
                INSTEAD_OF_TRIPOD
            }
        };
        turns.extend(scene.smooth(window, most_zoom, &mut patience)?);
    }
    let needs = turns.iter().zip(&bends).zip(edges);
    let zoom = needs.fold(1.0, |most: f64, ((turn, bends), edge)| {
        most.max(needed_zoom(turn, bends, edge.as_ref(), aspect))
    });
    // Без единой поправки приближать нечего.
    let zoom = if zoom > 1.0 { zoom * SPARE } else { zoom };
    let closer = Motion::from_parts(zoom, 0.0, [0.0; 2]);
    let frames = poses.iter().zip(turns).zip(bends).zip(edges);
    Ok(Steadied {
        aspect,
        frames: frames
            .map(|(((pose, turn), bends), edge)| SteadyFrame {
                from: pose.from,
                turn: turn.then(&closer),
                bends: Arc::new(bends),
                rim: edge.as_ref().map(|edge| edge.rim.clone()),
            })
            .collect(),
        zoom,
        hold_zoom,
        unseen: poses.iter().filter(|pose| !pose.is_sure).count() as f64
            / poses.len().max(1) as f64,
    })
}

impl Scene<'_> {
    fn seconds(&self, frame: usize) -> f64 {
        self.poses[frame].from.as_secs_f64()
    }

    /// Кадр `from` → кадр `to`.
    fn between(&self, from: usize, to: usize) -> Lean {
        let back = self.poses[from].motion.back().unwrap_or(Motion::STILL);
        Lean::of(&back.then(&self.poses[to].motion))
    }

    /// Все кадры стоят как один, и приближение, которое для этого нужно. Бесконечность — камера
    /// ушла так далеко, что не поможет никакое.
    fn still(&self, patience: &mut Patience<'_>) -> Result<(Vec<Motion>, f64)> {
        let leans = patience.each(self.poses.len(), |to| self.between(0, to))?;
        // Место посередине между крайними требует наименьшего приближения.
        let lowest = leans.iter().fold(leans[0], |a, b| a.zip(*b, f64::min));
        let highest = leans.iter().fold(leans[0], |a, b| a.zip(*b, f64::max));
        let middle = lowest.zip(highest, f64::midpoint).motion();
        let turns = self.poses.iter().map(|pose| {
            let to_first = pose.motion.back()?.then(&self.poses[0].motion);
            Some(to_first.then(&middle))
        });
        let Some(turns) = turns.collect::<Option<Vec<_>>>() else {
            return Ok((Vec::new(), f64::INFINITY));
        };
        let needs = patience.each(turns.len(), |frame| self.needed_zoom(frame, &turns[frame]))?;
        let most = needs.into_iter().fold(1.0, f64::max);
        Ok((turns, most))
    }

    fn smooth(
        &self,
        window: f64,
        most_zoom: f64,
        patience: &mut Patience<'_>,
    ) -> Result<Vec<Motion>> {
        let count = self.poses.len();
        let pace = (self.seconds(count - 1) - self.seconds(0)) / (count - 1).max(1) as f64;
        let still = vec![Motion::STILL; count];
        let corridor = 1.0 + (most_zoom - 1.0) * CORRIDOR;
        let widest = patience.each(count, |frame| {
            let mut windows = (0..ATTEMPTS).map(|number| window * NARROWING.powi(number as i32));
            let fits = |window: &f64| {
                let turn = self.average(frame, *window, &still).motion();
                self.needed_zoom(frame, &turn) <= corridor
            };
            windows.find(fits).unwrap_or(0.0)
        })?;
        let windows = self.eased(&widest);
        let mut leans =
            patience.each(count, |frame| self.average(frame, windows[frame], &still))?;
        // Совсем слабую стабилизацию короткие шаги сделали бы сильнее, чем просили.
        let step = (ROUND_WINDOW * pace).min(window / (ROUNDS as f64).sqrt());
        for round in 0..ROUNDS {
            // К концу шаги всё короче: нить ложится, а не бьётся о стенку.
            let step = step * (1.0 - round as f64 / ROUNDS as f64);
            let turns = patience.each(count, |frame| self.within(frame, leans[frame], corridor))?;
            leans = patience.each(count, |frame| self.average(frame, step, &turns))?;
        }
        patience.each(count, |frame| self.within(frame, leans[frame], most_zoom))
    }

    fn needed_zoom(&self, frame: usize, turn: &Motion) -> f64 {
        needed_zoom(
            turn,
            &self.bends[frame],
            self.edges[frame].as_ref(),
            self.aspect,
        )
    }

    /// Та же поправка, а если она выводит край картинки на экран — самая большая её доля, которая
    /// ещё годится.
    fn within(&self, frame: usize, lean: Lean, most_zoom: f64) -> Motion {
        let fits = |lean: Lean| self.needed_zoom(frame, &lean.motion()) <= most_zoom;
        if fits(lean) {
            return lean.motion();
        }
        let (mut good, mut bad) = (0.0, 1.0);
        for _ in 0..HALVINGS {
            let middle = f64::midpoint(good, bad);
            if fits(lean.times(middle)) {
                good = middle;
            } else {
                bad = middle;
            }
        }
        lean.times(good).motion()
    }

    /// Номера соседей не дальше `reach` секунд.
    fn near(&self, frame: usize, reach: f64) -> std::ops::Range<usize> {
        let now = self.seconds(frame);
        let start = self
            .poses
            .partition_point(|pose| pose.from.as_secs_f64() < now - reach);
        let end = self
            .poses
            .partition_point(|pose| pose.from.as_secs_f64() <= now + reach);
        start..end
    }

    /// Окно каждого кадра не шире, чем у соседей, и меняется плавно.
    fn eased(&self, windows: &[f64]) -> Vec<f64> {
        let narrowest: Vec<f64> = (0..windows.len())
            .map(|frame| {
                let near = &windows[self.near(frame, EASE)];
                near.iter().copied().fold(f64::INFINITY, f64::min)
            })
            .collect();
        (0..windows.len())
            .map(|frame| {
                let near = &narrowest[self.near(frame, EASE)];
                near.iter().sum::<f64>() / near.len() as f64
            })
            .collect()
    }

    /// Куда сдвинуть кадр, чтобы он встал на среднее место соседей. `turns` — как поправлены они сами.
    fn average(&self, frame: usize, window: f64, turns: &[Motion]) -> Lean {
        let near = self.near(frame, window * REACH);
        if window <= 0.0 || near.len() < 2 {
            return Lean::of(&turns[frame]);
        }
        let back = self.poses[frame].motion.back().unwrap_or(Motion::STILL);
        let seen = |other: usize| {
            let there = back.then(&self.poses[other].motion);
            Lean::of(&there.then(&turns[other]))
        };
        // У края сцены соседи есть с одной стороны, и среднее ушло бы туда. Недостающих отражаем
        // от крайнего кадра: путь за ним продолжается так же, как шёл.
        let last = self.poses.len() - 1;
        let radius = (frame - near.start).max(near.end - 1 - frame);
        let edge = |outside: usize, edge: usize, inside: usize| {
            let (edge_lean, inside) = (seen(edge), seen(inside));
            let away = self.seconds(frame) - self.seconds(edge);
            let step = (self.seconds(last) - self.seconds(0)) / last.max(1) as f64;
            let far = away.abs() + step * outside as f64;
            (
                edge_lean.zip(inside, |edge, inside| 2.0 * edge - inside),
                far,
            )
        };
        let (mut sum, mut whole) = (Lean::default(), 0.0);
        let mut add = |lean: Lean, away: f64| {
            let weight = weight(away / window);
            sum = sum.zip(lean, |sum, part| sum + part * weight);
            whole += weight;
        };
        for other in near {
            add(seen(other), self.seconds(other) - self.seconds(frame));
        }
        for outside in 1..=radius.saturating_sub(frame).min(last) {
            let (lean, away) = edge(outside, 0, outside);
            add(lean, away);
        }
        for outside in 1..=(frame + radius).saturating_sub(last).min(last) {
            let (lean, away) = edge(outside, last, last - outside);
            add(lean, away);
        }
        sum.times(1.0 / whole)
    }
}

/// Вес соседа, который отстоит на `share` окон. К краю дальности он сходит к нулю сам: иначе сосед на
/// самом краю, то попадая в окно, то нет, толкал бы путь.
fn weight(share: f64) -> f64 {
    let bell = |share: f64| (-0.5 * share * share).exp();
    (bell(share) - bell(REACH)).max(0.0)
}

/// Поправки изгибов: каждому узлу — среднее по соседним кадрам. Общий путь они не трогают.
fn calm_bends(poses: &[Pose], patience: &mut Patience<'_>) -> Result<Vec<Bends>> {
    let mut calm = Vec::with_capacity(poses.len());
    for scene in poses.chunk_by(|a, b| a.scene == b.scene) {
        for pose in scene {
            patience.step()?;
            let now = pose.from.as_secs_f64();
            let mut sum = [[0.0; 2]; COLUMNS * ROWS];
            let mut whole = 0.0;
            let first =
                scene.partition_point(|other| other.from.as_secs_f64() < now - BEND_WINDOW * REACH);
            let near = scene[first..]
                .iter()
                .take_while(|other| other.from.as_secs_f64() <= now + BEND_WINDOW * REACH);
            for other in near {
                let weight = weight((other.from.as_secs_f64() - now) / BEND_WINDOW);
                whole += weight;
                for (sum, bend) in sum.iter_mut().flatten().zip(other.bends.as_flattened()) {
                    *sum += f64::from(*bend) * weight;
                }
            }
            calm.push(std::array::from_fn(|node| {
                [0, 1].map(|axis| {
                    let wanted = sum[node][axis] / whole - f64::from(pose.bends[node][axis]);
                    // Мягкий предел: сильный изгиб слабеет плавно, а не упирается.
                    (MOST_BEND * (wanted / MOST_BEND).tanh()) as f32
                })
            }));
        }
    }
    Ok(calm)
}

/// Во сколько раз приблизить кадр, чтобы после поправки не было видно его краёв. Бесконечность —
/// середина экрана осталась вовсе без картинки.
fn needed_zoom(turn: &Motion, bends: &Bends, own: Option<&Edge>, aspect: f64) -> f64 {
    let edge = bends.iter().fold([0.0_f64; 2], |most, bend| {
        [0, 1].map(|axis| most[axis].max(f64::from(bend[axis].abs())))
    });
    if let Some(own) = own {
        // Изгиб меряется в картинке, а запас — в долях половины экрана.
        let slack = turn.scale() * (edge[0] / 0.5).max(edge[1] / (aspect / 2.0));
        return own.reach.needed_zoom(turn, slack, aspect);
    }
    let Some(back) = turn.back() else {
        return f64::INFINITY;
    };
    let half = [0.5 - edge[0], aspect / 2.0 - edge[1]];
    let middle = back.apply([0.0, 0.0]);
    // Какую часть пути от середины к углу экрана можно пройти, не выйдя за край картинки.
    let mut share = 1.0_f64;
    for corner in [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]] {
        let way = back.turn([corner[0], corner[1] * aspect]);
        for axis in 0..2 {
            let room = half[axis] - middle[axis] * way[axis].signum();
            if room <= 0.0 {
                return f64::INFINITY;
            }
            share = share.min(room / way[axis].abs().max(f64::EPSILON));
        }
    }
    1.0 / share
}
