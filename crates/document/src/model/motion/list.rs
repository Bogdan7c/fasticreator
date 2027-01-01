//! Все движения клипа и то, как они складываются в один момент.
use super::{
    Actor, Crowd, Edge, MIN_SECONDS, Motion, MotionKind, MotionPlace, MoveOrder, Movement, Pose,
    Subject, TextUnit, during::Clock, movement::Heading, seconds_of,
};
use crate::model::inherit::{Inherit, Way, pick, pick_listed};
use crate::model::weight::weighs;
use crate::model::{
    creative::EffectKind,
    ids::{IdAllocator, MotionId},
    time::Time,
};

/// Движения одного клипа в порядке, в котором их добавили.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClipMotions {
    list: Vec<Motion>,
    /// Насколько движения опережают клип. Не ноль только у показа под мышью: там движение идёт, а
    /// плеер стоит.
    ahead: Time,
}

essence::essence! {
    struct ClipMotions { list, ahead }
}

/// Позы всех частей одного вида в один момент.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitPoses {
    pub unit: TextUnit,
    pub poses: Vec<Pose>,
}

/// Одно движение, которое идёт по копиям клипа.
#[derive(Debug, Clone, PartialEq)]
pub struct CopyTurns {
    pub order: MoveOrder,
    /// От первой копии в очереди до последней, через равные доли.
    pub poses: Vec<Pose>,
}

/// Момент клипа: сколько прошло от его начала и сколько он длится.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Moment {
    now: f64,
    length: f64,
}

impl Inherit for ClipMotions {
    fn inherited(&self, then: &Self, now: &Self, _: Way) -> Self {
        let lists = [self, then, now].map(|motions| motions.list.as_slice());
        Self {
            list: pick_listed(lists, Motion::id, pick),
            ahead: now.ahead,
        }
    }
}

impl ClipMotions {
    pub const fn new(list: Vec<Motion>) -> Self {
        Self {
            list,
            ahead: Time::ZERO,
        }
    }

    /// Одно движение, которое опережает клип.
    pub(in crate::model) fn shown_ahead(motion: Motion, ahead: Time) -> Self {
        Self {
            list: vec![motion],
            ahead,
        }
    }

    /// Насколько движения опережают клип.
    pub const fn ahead(&self) -> Time {
        self.ahead
    }

    pub fn as_slice(&self) -> &[Motion] {
        &self.list
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn get(&self, id: MotionId) -> Option<&Motion> {
        self.list.iter().find(|motion| motion.id == id)
    }

    /// Включённые движения.
    pub fn active(&self) -> impl Iterator<Item = &Motion> {
        self.list.iter().filter(|motion| motion.is_on)
    }

    /// Сдвинется ли сама картинка или буква хоть раз. Переход из каталога рисуется отдельно, а у повторённого
    /// клипа движения «по копиям» двигают копии, но не картинку.
    pub fn poses_something(&self, crowd: Crowd) -> bool {
        self.active()
            .filter(|motion| !matches!(motion.kind, MotionKind::Join { .. }))
            .any(|motion| crowd == Crowd::Alone || !motion.kind.goes_by_copies())
    }

    /// Включённые виды без номеров: их уносят с собой готовые виды титров.
    pub fn kinds(&self) -> Vec<MotionKind> {
        self.list.iter().map(|motion| motion.kind.clone()).collect()
    }

    /// Самое долгое движение у края, как оно записано.
    pub fn longest_at(&self, edge: Edge) -> Option<&Motion> {
        let place = MotionPlace::from(edge);
        let at_edge = self.active().filter(|motion| motion.place() == place);
        // Из равных берётся первое: его человек добавил раньше.
        at_edge.reduce(|longest, motion| {
            if motion.kind.length() > longest.kind.length() {
                motion
            } else {
                longest
            }
        })
    }

    /// Доля своей длины, которая достаётся появлению и уходу. Меньше единицы у короткого клипа:
    /// вместе они в него не помещаются и ужимаются одинаково.
    fn share(&self, clip: Time) -> f64 {
        let seconds = |edge| {
            let length = self
                .longest_at(edge)
                .and_then(|motion| motion.kind.length());
            length.map_or(0.0, Time::as_secs_f64)
        };
        let both = seconds(Edge::In) + seconds(Edge::Out);
        (clip.as_secs_f64() / both.max(MIN_SECONDS)).min(1.0)
    }

    /// Сколько на самом деле длится движение у края клипа длиной `clip`.
    pub fn fitted_length(&self, motion: &Motion, clip: Time) -> Option<Time> {
        let length = motion.kind.length()?;
        let share = self.share(clip);
        Some(if share < 1.0 {
            seconds_of(length.as_secs_f64() * share).min(clip)
        } else {
            length
        })
    }

    /// Сколько у края занимает самое долгое движение.
    pub fn edge_length(&self, edge: Edge, clip: Time) -> Time {
        self.longest_at(edge)
            .and_then(|motion| self.fitted_length(motion, clip))
            .unwrap_or(Time::ZERO)
    }

    /// Переход из каталога, который играет у края, и сколько он идёт.
    pub fn join_at(&self, edge: Edge, clip: Time) -> Option<(&EffectKind, Time)> {
        self.active().find_map(|motion| match &motion.kind {
            MotionKind::Join {
                edge: own, effect, ..
            } if *own == edge => Some((effect, self.fitted_length(motion, clip)?)),
            _ => None,
        })
    }

    /// Все переходы из каталога, и выключенные тоже.
    pub fn effects(&self) -> impl Iterator<Item = &EffectKind> {
        self.list.iter().filter_map(|motion| match &motion.kind {
            MotionKind::Join { effect, .. } => Some(effect),
            _ => None,
        })
    }

    pub(in crate::model) fn effects_mut(&mut self) -> impl Iterator<Item = &mut EffectKind> {
        self.list
            .iter_mut()
            .filter_map(|motion| match &mut motion.kind {
                MotionKind::Join { effect, .. } => Some(effect),
                _ => None,
            })
    }

    /// Позы частей титра в момент `local` клипа длиной `clip`. Пусто — текст стоит на месте.
    /// `count` отвечает, сколько в тексте букв, слов или строк.
    pub fn poses_at(
        &self,
        local: Time,
        clip: Time,
        crowd: Crowd,
        count: impl Fn(TextUnit) -> usize,
    ) -> Vec<UnitPoses> {
        self.poses(local, clip, Actor::LETTERS.among(crowd), &count, |_| true)
    }

    /// Движения, которые идут по копиям клипа одно за другим. `copies` — сколько копий, `wanted` — какие
    /// движения нужны: рамку, например, ведут только те, что идут всё время.
    pub fn turns_at(
        &self,
        (local, clip): (Time, Time),
        actor: Actor,
        copies: u32,
        wanted: impl Fn(MotionPlace) -> bool,
    ) -> Vec<CopyTurns> {
        /// Поз в таблице. Между ними поза плавная, а нечётное число кладёт одну ровно посередине.
        const STEPS: usize = 129;
        let local = self.moved_on(local);
        self.active()
            .filter(|motion| wanted(motion.place()) && motion.kind.goes_by_copies())
            .filter_map(|motion| match &motion.kind {
                MotionKind::Move { edge, movement } => {
                    let (progress, heading) = self.passed(*edge, movement, (local, clip))?;
                    Some(CopyTurns {
                        order: movement.order,
                        poses: movement.copy_poses(copies, progress, heading, STEPS),
                    })
                }
                MotionKind::Cycle(cycle) => {
                    let passed =
                        Time::from_ticks(local.ticks().saturating_add(motion.begun.ticks()));
                    let clock = Clock { passed, local };
                    Some(CopyTurns {
                        order: cycle.order,
                        poses: cycle.copy_poses(clock, actor, STEPS),
                    })
                }
                MotionKind::Travel(_) | MotionKind::Join { .. } => None,
            })
            .collect()
    }

    /// Поза всей картинки в момент `local`.
    pub fn pose_at(&self, local: Time, clip: Time, actor: Actor) -> Pose {
        combined(self.poses(local, clip, actor, &|_| 1, |_| true))
    }

    /// Поза одних движений, которые идут всё время. На них картинка держится целиком, поэтому
    /// вместе с ней едут рамка и маски на экране. Появление же рамку не двигает: она стоит там,
    /// куда клип придёт.
    pub fn steady_pose_at(&self, local: Time, clip: Time, actor: Actor) -> Pose {
        let is_steady = |place| place == MotionPlace::During;
        combined(self.poses(local, clip, actor, &|_| 1, is_steady))
    }

    fn poses(
        &self,
        local: Time,
        clip: Time,
        actor: Actor,
        count: &impl Fn(TextUnit) -> usize,
        wanted: impl Fn(MotionPlace) -> bool,
    ) -> Vec<UnitPoses> {
        let local = self.moved_on(local);
        let count = |unit| {
            if actor.subject == Subject::Letters {
                count(unit)
            } else {
                1
            }
        };
        self.active()
            .filter(|motion| wanted(motion.place()))
            // Такие движения ведут каждую копию отдельно, а не всю картинку.
            .filter(|motion| actor.crowd == Crowd::Alone || !motion.kind.goes_by_copies())
            .filter_map(|motion| {
                let passed = Time::from_ticks(local.ticks().saturating_add(motion.begun.ticks()));
                let (unit, poses) = match &motion.kind {
                    MotionKind::Move { edge, movement } => {
                        let count = count(movement.unit);
                        let poses = self.moved_poses(*edge, movement, (local, clip), count)?;
                        (movement.unit, poses)
                    }
                    MotionKind::Cycle(cycle) => {
                        let parts = 0..count(cycle.unit);
                        let clock = Clock { passed, local };
                        let poses = parts.map(|index| cycle.pose(index, clock, actor));
                        (cycle.unit, poses.collect())
                    }
                    MotionKind::Travel(travel) => {
                        (TextUnit::Whole, vec![travel.pose(passed, actor)])
                    }
                    MotionKind::Join { .. } => return None,
                };
                Some(UnitPoses { unit, poses })
            })
            .collect()
    }

    /// Позы `count` частей под движением у края. `None` — оно уже кончилось или ещё не началось.
    pub(super) fn edge_poses(
        &self,
        motion: &Motion,
        local: Time,
        clip: Time,
        count: usize,
    ) -> Option<Vec<Pose>> {
        let MotionKind::Move { edge, movement } = &motion.kind else {
            return None;
        };
        self.moved_poses(*edge, movement, (self.moved_on(local), clip), count)
    }

    /// Момент, в который движения смотрят: их могли пустить вперёд.
    fn moved_on(&self, local: Time) -> Time {
        Time::from_ticks(local.ticks().saturating_add(self.ahead.ticks()))
    }

    fn moved_poses(
        &self,
        edge: Edge,
        movement: &Movement,
        (local, clip): (Time, Time),
        count: usize,
    ) -> Option<Vec<Pose>> {
        let (progress, heading) = self.passed(edge, movement, (local, clip))?;
        Some(movement.poses(count, progress, heading))
    }

    /// Какая доля движения у края прошла и куда оно ведёт. `None` — оно уже кончилось или ещё не началось.
    fn passed(
        &self,
        edge: Edge,
        movement: &Movement,
        (local, clip): (Time, Time),
    ) -> Option<(f64, Heading)> {
        let moment = Moment {
            now: local.as_secs_f64(),
            length: clip.as_secs_f64(),
        };
        let length = movement.duration.as_secs_f64() * self.share(clip);
        moment.passed(edge, length)
    }

    // Правки.

    pub(in crate::model) fn push(&mut self, motion: Motion) {
        // Два перехода разом у одного края не нарисовать: новый встаёт на место прежнего.
        if let MotionKind::Join { edge, .. } = motion.kind {
            self.remove_join(edge);
        }
        self.list.push(motion);
    }

    /// Склейка с соседом занимает край: свой переход на нём больше не нужен.
    pub(in crate::model) fn remove_join(&mut self, taken: Edge) {
        self.list.retain(
            |motion| !matches!(motion.kind, MotionKind::Join { edge, .. } if edge == taken),
        );
    }

    pub(in crate::model) fn get_mut(&mut self, id: MotionId) -> Option<&mut Motion> {
        self.list.iter_mut().find(|motion| motion.id == id)
    }

    pub(in crate::model) fn ids_at(&self, place: MotionPlace) -> Vec<MotionId> {
        let there = self.active().filter(|motion| motion.place() == place);
        there.map(Motion::id).collect()
    }

    /// `false` — такого движения нет.
    pub(in crate::model) fn remove(&mut self, id: MotionId) -> bool {
        let before = self.list.len();
        self.list.retain(|motion| motion.id != id);
        self.list.len() != before
    }

    /// Те же движения под новыми номерами: у двух клипов номера общими не бывают.
    /// Те же движения с номерами копии: что было в `own`, получает номер из `copy`, а остальное — новый.
    pub(in crate::model) fn numbered_as(
        &self,
        own: &Self,
        copy: &Self,
        ids: &mut IdAllocator,
    ) -> Self {
        let mut numbered = self.clone();
        for motion in &mut numbered.list {
            let mut pairs = own.list.iter().zip(&copy.list);
            let same = pairs.find(|(own, _)| own.id == motion.id);
            motion.id = same.map_or_else(|| ids.motion_like(motion.id), |(_, copy)| copy.id);
        }
        numbered
    }

    pub(in crate::model) fn with_fresh_ids(&self, ids: &mut IdAllocator) -> Self {
        let renamed = self.list.iter().map(|motion| Motion {
            id: ids.motion_like(motion.id),
            ..motion.clone()
        });
        Self::new(renamed.collect())
    }

    /// Делит движения с правой половиной разрезанного клипа: появление остаётся слева, уход —
    /// справа, а то, что идёт всё время, справа продолжается с того же места.
    pub(in crate::model) fn divide(&mut self, right: &mut Self, left_length: Time) {
        self.list
            .retain(|motion| motion.place() != MotionPlace::Out);
        right
            .list
            .retain(|motion| motion.place() != MotionPlace::In);
        for motion in &mut right.list {
            motion.begun =
                Time::from_ticks(motion.begun.ticks().saturating_add(left_length.ticks()));
        }
    }

    /// Продолжает ли `next` эти движения так, что шва не видно. `length` — длина клипа до шва.
    pub(in crate::model) fn flow_into(&self, next: &Self, length: Time) -> bool {
        let is_open = |motions: &Self, place| motions.list.iter().all(|one| one.place() != place);
        let middle = |motions: &Self, shift: Time| -> Vec<(MotionKind, bool, i64)> {
            let there = motions.list.iter();
            let there = there.filter(|one| one.place() == MotionPlace::During);
            let known = there.map(|one| {
                let begun = one.begun.ticks().saturating_add(shift.ticks());
                (one.kind.clone(), one.is_on, begun)
            });
            known.collect()
        };
        is_open(self, MotionPlace::Out)
            && is_open(next, MotionPlace::In)
            && middle(self, length) == middle(next, Time::ZERO)
    }

    /// Движения застывшего кадра, который вынут из клипа в момент `local`: он не приходит и не
    /// уходит, а то, что шло всё время, продолжается.
    pub(in crate::model) fn middle_from(mut self, local: Time) -> Self {
        self.list
            .retain(|motion| motion.place() == MotionPlace::During);
        for motion in &mut self.list {
            motion.begun = Time::from_ticks(motion.begun.ticks().saturating_add(local.ticks()));
        }
        self
    }

    /// Берёт уход правой половины: клипы срослись.
    pub(in crate::model) fn end_like(&mut self, right: &Self) {
        self.list
            .retain(|motion| motion.place() != MotionPlace::Out);
        let ending = right
            .list
            .iter()
            .filter(|one| one.place() == MotionPlace::Out);
        self.list.extend(ending.cloned());
    }

    /// Выглядят ли оба набора одинаково: кроме самих настроек важен и звук, под который они идут.
    pub fn looks_like(&self, other: &Self) -> bool {
        let pairs = || self.list.iter().zip(&other.list);
        self == other
            && pairs().all(
                |(one, another)| match (one.kind.ear(), another.kind.ear()) {
                    (Some(one), Some(another)) => one.hears_like(another),
                    (one, another) => one.is_none() && another.is_none(),
                },
            )
    }

    /// Одинаковы ли движения, если не смотреть на номера.
    pub fn same_as(&self, other: &Self) -> bool {
        self.list.len() == other.list.len()
            && self.list.iter().zip(&other.list).all(|(one, another)| {
                one.is_on == another.is_on && one.begun == another.begun && one.kind == another.kind
            })
    }
}

impl Moment {
    /// Какая доля движения у края прошла. `None` — оно уже кончилось или ещё не началось.
    fn passed(self, edge: Edge, length: f64) -> Option<(f64, Heading)> {
        match edge {
            Edge::In => (self.now < length).then(|| (self.now / length, Heading::ToRest)),
            Edge::Out => {
                let left = self.length - self.now;
                (left < length).then(|| (1.0 - left / length, Heading::Away))
            }
        }
    }
}

fn combined(parts: Vec<UnitPoses>) -> Pose {
    let poses = parts.into_iter().flat_map(|part| part.poses);
    poses.fold(Pose::REST, Pose::with)
}

weighs!(ClipMotions {
    heap: [list],
    lists: [],
    plain: [ahead],
    shared: [],
});
