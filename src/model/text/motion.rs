//! Анимация титра: появление, уход и движение между ними — по буквам, словам или строкам.
//!
//! Общая длительность не зависит от длины текста: сколько бы букв ни было, титр появится за
//! одно и то же время.
use crate::model::{
    keyframe::{Curve, CurveHandle, Easing, EasingPreset},
    time::Time,
};

/// Что движется как одно целое.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextUnit {
    Letter,
    Word,
    Line,
    Whole,
}

impl TextUnit {
    pub const ALL: [Self; 4] = [Self::Letter, Self::Word, Self::Line, Self::Whole];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Letter => "Letters",
            Self::Word => "Words",
            Self::Line => "Lines",
            Self::Whole => "Whole text",
        }
    }
}

/// Кто начинает двигаться первым.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveOrder {
    Forward,
    Backward,
    FromCenter,
    ToCenter,
    Random,
}

impl MoveOrder {
    pub const ALL: [Self; 5] = [
        Self::Forward,
        Self::Backward,
        Self::FromCenter,
        Self::ToCenter,
        Self::Random,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Forward => "First to last",
            Self::Backward => "Last to first",
            Self::FromCenter => "From center",
            Self::ToCenter => "To center",
            Self::Random => "Random",
        }
    }

    /// Очередь каждой из `count` частей: ноль — первая.
    fn ranks(self, count: usize) -> Vec<f64> {
        let last = count.saturating_sub(1) as f64;
        let forward = (0..count).map(|index| index as f64);
        match self {
            Self::Forward => forward.collect(),
            Self::Backward => forward.map(|index| last - index).collect(),
            Self::FromCenter => forward.map(|index| (index - last / 2.0).abs()).collect(),
            Self::ToCenter => forward
                .map(|index| last / 2.0 - (index - last / 2.0).abs())
                .collect(),
            Self::Random => {
                let mut order: Vec<usize> = (0..count).collect();
                // Порядок случайный на вид, но всегда один: кадр обязан повторяться.
                order.sort_by_key(|index| scramble(*index as u64));
                let mut ranks = vec![0.0; count];
                for (rank, index) in order.into_iter().enumerate() {
                    ranks[index] = rank as f64;
                }
                ranks
            }
        }
    }
}

/// Перемешивает биты числа (splitmix64).
fn scramble(value: u64) -> u64 {
    let mut mixed = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

/// Положение части текста относительно её обычного места.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextPose {
    /// Сдвиг вправо и вниз, проценты кегля.
    pub x: f32,
    pub y: f32,
    /// Проценты обычного размера.
    pub scale: f32,
    /// Градусы по часовой стрелке.
    pub rotation: f32,
    /// Проценты кегля.
    pub blur: f32,
    /// Проценты.
    pub opacity: f32,
}

impl TextPose {
    /// На своём месте.
    pub const REST: Self = Self {
        x: 0.0,
        y: 0.0,
        scale: 100.0,
        rotation: 0.0,
        blur: 0.0,
        opacity: 100.0,
    };

    /// Поза между этой (`share` = 0) и обычным местом (`share` = 1). Ход может ненадолго
    /// перелететь за единицу: так работает отскок.
    fn towards_rest(self, share: f64) -> Self {
        let share = share as f32;
        let mix = |from: f32, to: f32| from + (to - from) * share;
        Self {
            x: mix(self.x, 0.0),
            y: mix(self.y, 0.0),
            scale: mix(self.scale, 100.0).max(0.0),
            rotation: mix(self.rotation, 0.0),
            blur: mix(self.blur, 0.0).max(0.0),
            opacity: mix(self.opacity, 100.0).clamp(0.0, 100.0),
        }
    }
}

/// Появление или уход.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextMove {
    /// Откуда титр приходит или куда уходит.
    pub pose: TextPose,
    pub unit: TextUnit,
    pub order: MoveOrder,
    /// Время на весь текст.
    pub duration: Time,
    /// 0 — части движутся строго по одной, 100 — все вместе.
    pub overlap: f32,
    pub easing: Easing,
}

/// Движение, пока титр на экране.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CycleKind {
    Pulse,
    Wave,
    Swing,
    Shake,
    Blink,
}

impl CycleKind {
    pub const ALL: [Self; 5] = [
        Self::Pulse,
        Self::Wave,
        Self::Swing,
        Self::Shake,
        Self::Blink,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Pulse => "Pulse",
            Self::Wave => "Wave",
            Self::Swing => "Swing",
            Self::Shake => "Shake",
            Self::Blink => "Blink",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextCycle {
    pub kind: CycleKind,
    pub unit: TextUnit,
    /// Проценты: сто — заметно, но читаемо.
    pub strength: f32,
    /// Время одного повтора.
    pub period: Time,
}

impl TextCycle {
    pub fn new(kind: CycleKind) -> Self {
        let (unit, seconds) = match kind {
            CycleKind::Pulse => (TextUnit::Whole, 1.2),
            CycleKind::Wave => (TextUnit::Letter, 1.6),
            CycleKind::Swing => (TextUnit::Whole, 2.0),
            CycleKind::Shake => (TextUnit::Letter, 0.5),
            CycleKind::Blink => (TextUnit::Whole, 1.0),
        };
        Self {
            kind,
            unit,
            strength: 50.0,
            period: seconds_of(seconds),
        }
    }

    fn pose(&self, index: usize, local: Time) -> TextPose {
        let period = self.period.as_secs_f64().max(MIN_DURATION);
        // Соседние части чуть отстают друг от друга.
        let turns = local.as_secs_f64() / period - index as f64 / 8.0;
        let swing = (turns * std::f64::consts::TAU).sin() as f32;
        let strength = self.strength / 100.0;
        let mut pose = TextPose::REST;
        match self.kind {
            CycleKind::Pulse => pose.scale = 100.0 + 15.0 * strength * swing,
            CycleKind::Wave => pose.y = 30.0 * strength * swing,
            CycleKind::Swing => pose.rotation = 12.0 * strength * swing,
            CycleKind::Shake => {
                // Восемь новых мест за период, между ними переход плавный.
                let steps = local.as_secs_f64() / period * 8.0;
                let (step, share) = (steps.floor(), steps.fract() as f32);
                let place = |step: f64, axis: u64| {
                    let seed = scramble(step as u64 * 2 + axis) ^ scramble(index as u64 + 77);
                    (scramble(seed) % 2001) as f32 / 1000.0 - 1.0
                };
                let axis = |axis| {
                    let (from, to) = (place(step, axis), place(step + 1.0, axis));
                    (from + (to - from) * share) * 12.0 * strength
                };
                (pose.x, pose.y) = (axis(0), axis(1));
            }
            CycleKind::Blink => pose.opacity = 100.0 - 50.0 * strength.min(2.0) * (1.0 - swing),
        }
        pose.opacity = pose.opacity.clamp(0.0, 100.0);
        pose
    }
}

/// Короче не бывает: иначе пришлось бы делить на ноль.
const MIN_DURATION: f64 = 0.01;

fn seconds_of(seconds: f64) -> Time {
    Time::try_from_secs_f64(seconds).unwrap_or(Time::ZERO)
}

/// Анимация титра целиком.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TextMotion {
    pub entrance: Option<TextMove>,
    pub exit: Option<TextMove>,
    pub cycle: Option<TextCycle>,
}

/// Позы всех частей одного вида в один момент.
#[derive(Debug, Clone, PartialEq)]
pub struct UnitPoses {
    pub unit: TextUnit,
    pub poses: Vec<TextPose>,
}

impl TextMotion {
    pub const fn is_still(&self) -> bool {
        self.entrance.is_none() && self.exit.is_none() && self.cycle.is_none()
    }

    /// Длительности появления и ухода, которые помещаются в клип: короткому клипу они
    /// достаются в прежней пропорции.
    fn fitted(&self, clip: Time) -> (f64, f64) {
        let seconds =
            |part: &Option<TextMove>| part.map_or(0.0, |part| part.duration.as_secs_f64());
        let (entrance, exit) = (seconds(&self.entrance), seconds(&self.exit));
        let share = (clip.as_secs_f64() / (entrance + exit).max(MIN_DURATION)).min(1.0);
        (entrance * share, exit * share)
    }

    /// Позы в момент `local` клипа длиной `clip`. Пусто — текст стоит на месте. `count`
    /// отвечает, сколько в тексте букв, слов или строк.
    pub fn poses_at(
        &self,
        local: Time,
        clip: Time,
        count: impl Fn(TextUnit) -> usize,
    ) -> Vec<UnitPoses> {
        let (entrance, exit) = self.fitted(clip);
        let now = local.as_secs_f64();
        let left = clip.as_secs_f64() - now;
        let mut moves = Vec::new();
        if let Some(part) = self.entrance.filter(|_| now < entrance) {
            moves.push(UnitPoses {
                unit: part.unit,
                poses: part.poses(count(part.unit), now / entrance, false),
            });
        }
        if let Some(part) = self.exit.filter(|_| left < exit) {
            moves.push(UnitPoses {
                unit: part.unit,
                poses: part.poses(count(part.unit), 1.0 - left / exit, true),
            });
        }
        if let Some(cycle) = self.cycle {
            moves.push(UnitPoses {
                unit: cycle.unit,
                poses: (0..count(cycle.unit))
                    .map(|index| cycle.pose(index, local))
                    .collect(),
            });
        }
        moves
    }
}

impl TextMove {
    /// Позы в момент `progress` (0..1) всего движения.
    fn poses(&self, count: usize, progress: f64, leaving: bool) -> Vec<TextPose> {
        let ranks = self.order.ranks(count);
        let longest = ranks.iter().copied().fold(0.0, f64::max);
        let gap = 1.0 - f64::from(self.overlap).clamp(0.0, 100.0) / 100.0;
        // Доля общего времени на одну часть; последняя заканчивает ровно в конце.
        let own = 1.0 / (1.0 + longest * gap);
        ranks
            .into_iter()
            .map(|rank| {
                let share = ((progress - rank * gap * own) / own).clamp(0.0, 1.0);
                // Кривая считается приближённо, а края обязаны быть точными: спрятанная буква
                // не должна просвечивать.
                let moved = if share <= 0.0 || share >= 1.0 {
                    share
                } else {
                    self.easing.progress(share)
                };
                self.pose
                    .towards_rest(if leaving { 1.0 - moved } else { moved })
            })
            .collect()
    }
}

/// Готовое движение: набор тех же ручек с именем.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MovePreset {
    Fade,
    Typewriter,
    Rise,
    Drop,
    Slide,
    Zoom,
    Pop,
    Blur,
    Spin,
}

impl MovePreset {
    pub const ALL: [Self; 9] = [
        Self::Fade,
        Self::Typewriter,
        Self::Rise,
        Self::Drop,
        Self::Slide,
        Self::Zoom,
        Self::Pop,
        Self::Blur,
        Self::Spin,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Fade => "Fade",
            Self::Typewriter => "Typewriter",
            Self::Rise => "Rise",
            Self::Drop => "Drop",
            Self::Slide => "Slide",
            Self::Zoom => "Zoom",
            Self::Pop => "Pop",
            Self::Blur => "Blur",
            Self::Spin => "Spin",
        }
    }

    pub fn movement(self) -> TextMove {
        let hidden = TextPose {
            opacity: 0.0,
            ..TextPose::REST
        };
        let base = TextMove {
            pose: hidden,
            unit: TextUnit::Letter,
            order: MoveOrder::Forward,
            duration: seconds_of(0.8),
            overlap: 80.0,
            easing: EasingPreset::SmoothFinish.easing(),
        };
        let from = |pose: TextPose| TextMove { pose, ..base };
        match self {
            Self::Fade => TextMove {
                unit: TextUnit::Whole,
                duration: seconds_of(0.5),
                easing: EasingPreset::Linear.easing(),
                ..base
            },
            Self::Typewriter => TextMove {
                duration: seconds_of(1.5),
                overlap: 0.0,
                easing: Easing::Hold,
                ..base
            },
            Self::Rise => from(TextPose { y: 60.0, ..hidden }),
            Self::Drop => from(TextPose { y: -60.0, ..hidden }),
            Self::Slide => TextMove {
                unit: TextUnit::Word,
                overlap: 60.0,
                ..from(TextPose {
                    x: -150.0,
                    ..hidden
                })
            },
            Self::Zoom => TextMove {
                unit: TextUnit::Whole,
                duration: seconds_of(0.6),
                ..from(TextPose {
                    scale: 40.0,
                    ..hidden
                })
            },
            Self::Pop => TextMove {
                unit: TextUnit::Word,
                overlap: 50.0,
                easing: overshoot(),
                ..from(TextPose {
                    scale: 0.0,
                    ..hidden
                })
            },
            Self::Blur => from(TextPose {
                blur: 60.0,
                ..hidden
            }),
            Self::Spin => TextMove {
                overlap: 70.0,
                ..from(TextPose {
                    rotation: -90.0,
                    scale: 50.0,
                    ..hidden
                })
            },
        }
    }

    /// Чему равно это движение; `None` — его уже подправили руками. Длительность не в счёт.
    pub fn of(movement: &TextMove) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| {
            let ready = preset.movement();
            TextMove {
                duration: movement.duration,
                ..ready
            } == *movement
        })
    }
}

/// Ход с лёгким перелётом и возвратом.
fn overshoot() -> Easing {
    match (CurveHandle::new(0.3, 1.5), CurveHandle::new(0.6, 1.0)) {
        (Some(start), Some(finish)) => Easing::Curve(Curve { start, finish }),
        _ => EasingPreset::SmoothFinish.easing(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: f64) -> Time {
        seconds_of(seconds)
    }

    fn poses(motion: &TextMotion, now: f64) -> Vec<TextPose> {
        let moves = motion.poses_at(at(now), at(10.0), |_| 5);
        moves.into_iter().flat_map(|unit| unit.poses).collect()
    }

    fn entrance(preset: MovePreset) -> TextMotion {
        TextMotion {
            entrance: Some(preset.movement()),
            ..TextMotion::default()
        }
    }

    #[test]
    fn a_typewriter_shows_letters_one_after_another_and_ends_in_time() {
        let motion = entrance(MovePreset::Typewriter);
        let shown = |now| {
            let poses = poses(&motion, now);
            poses.iter().filter(|pose| pose.opacity > 0.0).count()
        };
        assert_eq!(shown(0.0), 0);
        assert_eq!(shown(0.35), 1);
        assert_eq!(shown(0.95), 3);
        assert!(
            poses(&motion, 1.5).is_empty(),
            "дальше текст стоит на месте"
        );
    }

    #[test]
    fn every_move_starts_hidden_and_ends_at_rest() {
        for preset in MovePreset::ALL {
            for order in MoveOrder::ALL {
                let mut motion = entrance(preset);
                let part = motion.entrance.as_mut().unwrap();
                part.order = order;
                let length = part.duration.as_secs_f64();
                assert!(poses(&motion, 0.0).iter().all(|pose| pose.opacity == 0.0));
                let last = poses(&motion, length * 0.99999);
                for pose in last.iter().filter(|_| part_is_smooth(preset)) {
                    assert!((pose.opacity - 100.0).abs() < 0.5, "{preset:?} {pose:?}");
                    assert!(pose.x.abs() + pose.y.abs() < 1.0, "{preset:?} {pose:?}");
                    assert!((pose.scale - 100.0).abs() < 1.0, "{preset:?} {pose:?}");
                }
            }
        }
    }

    /// У печатной машинки последняя буква появляется ровно в конце.
    fn part_is_smooth(preset: MovePreset) -> bool {
        preset != MovePreset::Typewriter
    }

    #[test]
    fn leaving_mirrors_appearing() {
        let motion = TextMotion {
            exit: Some(MovePreset::Rise.movement()),
            ..TextMotion::default()
        };
        assert!(poses(&motion, 5.0).is_empty());
        let start = poses(&motion, 9.2 + 1e-4);
        assert!(start.iter().all(|pose| pose.opacity > 99.0));
        let end = poses(&motion, 10.0);
        assert!(end.iter().all(|pose| pose.opacity == 0.0 && pose.y == 60.0));
        // Первой уходит первая буква.
        let middle = poses(&motion, 9.5);
        assert!(middle[0].opacity < middle[4].opacity);
    }

    #[test]
    fn a_short_clip_shares_its_time_between_both_moves() {
        let long = |preset: MovePreset| TextMove {
            duration: at(3.0),
            ..preset.movement()
        };
        let motion = TextMotion {
            entrance: Some(long(MovePreset::Fade)),
            exit: Some(long(MovePreset::Fade)),
            cycle: None,
        };
        let opacity = |now: f64| {
            let moves = motion.poses_at(at(now), at(2.0), |_| 1);
            assert_eq!(
                moves.len(),
                usize::from(now != 1.0),
                "движения не накладываются"
            );
            moves.first().map_or(100.0, |unit| unit.poses[0].opacity)
        };
        assert_eq!(opacity(0.0), 0.0);
        assert!((opacity(0.5) - 50.0).abs() < 1.0);
        assert_eq!(opacity(1.0), 100.0);
        assert!((opacity(1.5) - 50.0).abs() < 1.0);
    }

    #[test]
    fn a_random_order_is_always_the_same_and_uses_every_place() {
        let first = MoveOrder::Random.ranks(20);
        assert_eq!(first, MoveOrder::Random.ranks(20));
        assert_ne!(first, MoveOrder::Forward.ranks(20));
        let mut sorted = first;
        sorted.sort_by(f64::total_cmp);
        assert_eq!(sorted, MoveOrder::Forward.ranks(20));
    }

    #[test]
    fn cycles_stay_readable_and_repeat() {
        for kind in CycleKind::ALL {
            let cycle = TextCycle::new(kind);
            for step in 0..200 {
                let pose = cycle.pose(3, at(f64::from(step) * 0.05));
                assert!((80.0..=120.0).contains(&pose.scale), "{kind:?}");
                assert!(pose.x.abs() <= 30.0 && pose.y.abs() <= 30.0, "{kind:?}");
            }
        }
    }

    #[test]
    fn an_edited_move_is_no_longer_a_preset() {
        for preset in MovePreset::ALL {
            let mut movement = preset.movement();
            movement.duration = at(4.0);
            assert_eq!(MovePreset::of(&movement), Some(preset));
            movement.pose.rotation += 7.0;
            assert_eq!(MovePreset::of(&movement), None);
        }
    }
}
