//! Движение, пока клип на экране: повтор и медленный ход.
use super::{Actor, MIN_SECONDS, Pose, Subject, TextUnit, scramble, seconds_of};
use crate::model::time::Time;

/// Движение, которое повторяется.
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
        Self::Swing,
        Self::Shake,
        Self::Wave,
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

/// Что делать с краем кадра, который показался из-под сдвинутой картинки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Edges {
    /// Картинка чуть увеличена: пустоты за её краем не видно.
    Covered,
    Bare,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cycle {
    pub kind: CycleKind,
    pub unit: TextUnit,
    /// Проценты: сто — заметно, но читаемо.
    pub strength: f32,
    /// Время одного повтора.
    pub period: Time,
    pub edges: Edges,
}

/// Во сколько раз размах у картинки меньше, чем у буквы: он считается от кадра, а не от кегля.
const PICTURE_SWEEP: f32 = 0.2;
/// На сколько процентов меняется размер и на сколько градусов качается клип при силе в сто
/// процентов. Человек правит саму силу.
const PULSE: f32 = 15.0;
const SWING: f32 = 12.0;

impl Cycle {
    pub fn new(kind: CycleKind, subject: Subject) -> Self {
        let (unit, seconds) = match kind {
            CycleKind::Pulse => (TextUnit::Whole, 1.2),
            CycleKind::Wave => (TextUnit::Letter, 1.6),
            CycleKind::Swing => (TextUnit::Whole, 2.0),
            CycleKind::Shake => (TextUnit::Letter, 0.5),
            CycleKind::Blink => (TextUnit::Whole, 1.0),
        };
        let is_text = subject == Subject::Letters;
        Self {
            kind,
            unit: if is_text { unit } else { TextUnit::Whole },
            strength: 50.0,
            period: seconds_of(seconds),
            // Мигающая картинка с места не сходит, а у титра края нет.
            edges: if is_text || kind == CycleKind::Blink {
                Edges::Bare
            } else {
                Edges::Covered
            },
        }
    }

    /// Самый большой сдвиг, проценты.
    fn sweep(&self, subject: Subject) -> f32 {
        let own = match self.kind {
            CycleKind::Wave => 30.0,
            CycleKind::Shake => 12.0,
            CycleKind::Pulse | CycleKind::Swing | CycleKind::Blink => 0.0,
        };
        let share = match subject {
            Subject::Letters => 1.0,
            Subject::Picture | Subject::Layer => PICTURE_SWEEP,
        };
        own * share * self.strength / 100.0
    }

    /// Поза части `index` через `passed` времени движения.
    pub(super) fn pose(&self, index: usize, passed: Time, actor: Actor) -> Pose {
        let period = self.period.as_secs_f64().max(MIN_SECONDS);
        // Соседние части чуть отстают друг от друга.
        let turns = passed.as_secs_f64() / period - index as f64 / 8.0;
        let swing = (turns * std::f64::consts::TAU).sin() as f32;
        let strength = self.strength / 100.0;
        let sweep = self.sweep(actor.subject);
        let mut pose = Pose::REST;
        match self.kind {
            CycleKind::Pulse => pose.scale = 100.0 + PULSE * strength * swing,
            CycleKind::Wave => pose.y = sweep * swing,
            CycleKind::Swing => pose.rotation = SWING * strength * swing,
            CycleKind::Shake => {
                // Восемь новых мест за период, между ними переход плавный.
                let steps = passed.as_secs_f64() / period * 8.0;
                let (step, share) = (steps.floor(), steps.fract() as f32);
                let place = |step: f64, axis: u64| {
                    let seed = scramble(step as u64 * 2 + axis) ^ scramble(index as u64 + 77);
                    (scramble(seed) % 2001) as f32 / 1000.0 - 1.0
                };
                let axis = |axis| {
                    let (from, to) = (place(step, axis), place(step + 1.0, axis));
                    (from + (to - from) * share) * sweep
                };
                (pose.x, pose.y) = (axis(0), axis(1));
            }
            CycleKind::Blink => pose.opacity = 100.0 - 50.0 * strength.min(2.0) * (1.0 - swing),
        }
        pose.opacity = pose.opacity.clamp(0.0, 100.0);
        if self.edges == Edges::Bare {
            return pose;
        }
        // Увеличение постоянное, по самому большому размаху: иначе картинка ещё и дышала бы.
        let furthest = match self.kind {
            CycleKind::Pulse => Pose {
                scale: 100.0 - PULSE * strength,
                ..Pose::REST
            },
            CycleKind::Swing => Pose {
                rotation: SWING * strength,
                ..Pose::REST
            },
            CycleKind::Wave | CycleKind::Shake | CycleKind::Blink => Pose {
                x: sweep,
                y: sweep,
                ..Pose::REST
            },
        };
        Pose {
            scale: pose.scale * spare(furthest, actor),
            ..pose
        }
    }
}

/// Готовый медленный ход.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TravelPreset {
    Drift,
    Grow,
    Turn,
}

impl TravelPreset {
    pub const ALL: [Self; 3] = [Self::Drift, Self::Grow, Self::Turn];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Drift => "Drift",
            Self::Grow => "Grow",
            Self::Turn => "Turn",
        }
    }

    pub fn travel(self, subject: Subject) -> Travel {
        let is_text = subject == Subject::Letters;
        let still = Travel {
            x: 0.0,
            y: 0.0,
            zoom: 0.0,
            turn: 0.0,
            edges: Edges::Bare,
        };
        match self {
            Self::Drift => Travel {
                x: if is_text { 15.0 } else { 1.0 },
                edges: if is_text { Edges::Bare } else { Edges::Covered },
                ..still
            },
            Self::Grow => Travel { zoom: 2.0, ..still },
            Self::Turn => Travel {
                turn: 10.0,
                ..still
            },
        }
    }

    /// Имя, под которым ход узнаёт человек: по тому, что в нём движется.
    pub const fn nearest(travel: &Travel) -> Self {
        if travel.x != 0.0 || travel.y != 0.0 {
            Self::Drift
        } else if travel.turn != 0.0 {
            Self::Turn
        } else {
            Self::Grow
        }
    }
}

/// Медленный ход в одну сторону. Задан скоростью, поэтому длина клипа и разрез его не меняют.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Travel {
    /// Проценты в секунду, вправо и вниз.
    pub x: f32,
    pub y: f32,
    /// Проценты размера в секунду.
    pub zoom: f32,
    /// Градусы в секунду по часовой стрелке.
    pub turn: f32,
    pub edges: Edges,
}

/// Мельче клип от долгого хода не становится: у нулевого размера нет ни ручек, ни маски.
const SMALLEST: f32 = 1.0;

impl Travel {
    pub(super) fn pose(&self, passed: Time, actor: Actor) -> Pose {
        let seconds = passed.as_secs_f64() as f32;
        let (x, y) = (self.x * seconds, self.y * seconds);
        let pose = Pose {
            x,
            y,
            scale: (100.0 + self.zoom * seconds).max(SMALLEST),
            rotation: self.turn * seconds,
            ..Pose::REST
        };
        match self.edges {
            Edges::Bare => pose,
            Edges::Covered => {
                let moved = Pose {
                    scale: 100.0,
                    ..pose
                };
                Pose {
                    scale: pose.scale * spare(moved, actor),
                    ..pose
                }
            }
        }
    }
}

/// Во сколько раз увеличить картинку на весь кадр, чтобы в позе `pose` она его закрывала.
fn spare(pose: Pose, actor: Actor) -> f32 {
    let (sine, cosine) = pose.rotation.to_radians().sin_cos();
    let (sine, cosine) = (sine.abs(), cosine.abs());
    // Углы кадра в осях повёрнутой картинки, в долях её половины; сдвиг просит столько же с каждой
    // стороны.
    let x = 1.0 + 2.0 * pose.x.abs() / 100.0;
    let y = 1.0 + 2.0 * pose.y.abs() / 100.0;
    let wide = x * cosine + y * sine / actor.aspect;
    let tall = x * sine * actor.aspect + y * cosine;
    wide.max(tall) * 100.0 / pose.scale.max(SMALLEST)
}
