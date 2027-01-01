//! Движение, пока клип на экране: повтор и медленный ход.
use super::{
    Actor, MIN_SECONDS, MotionParameter, MoveOrder, Pose, Subject, TextUnit, scramble, seconds_of,
};
use crate::model::{ear::Ear, inherit::inherits, time::Time};

/// Движение, которое повторяется.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CycleKind {
    Pulse,
    Wave,
    Swing,
    Shake,
    Blink,
}

essence::essence! {
    enum CycleKind { Pulse, Wave, Swing, Shake, Blink }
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

essence::essence! {
    enum Edges { Covered, Bare }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cycle {
    pub kind: CycleKind,
    pub unit: TextUnit,
    /// Проценты: сто — заметно, но читаемо.
    pub strength: f32,
    /// Время одного повтора.
    pub period: Time,
    pub edges: Edges,
    /// Чем движение слушает звук. `None` — повторяется само.
    pub ear: Option<Ear>,
    /// Кто из копий клипа начинает и за сколько волна доходит до последней. Буквы идут по порядку.
    pub order: MoveOrder,
    pub crossing: Time,
}

essence::essence! {
    struct Cycle { kind, unit, strength, period, edges, ear, order, crossing }
}

inherits!(Cycle { kind, unit, strength, period, edges, ear, order, crossing; });

/// Два счёта времени одного мгновения.
#[derive(Debug, Clone, Copy)]
pub(super) struct Clock {
    /// Сколько движение уже идёт: у правой половины разрезанного клипа больше, чем у самого клипа.
    pub passed: Time,
    /// Время от начала клипа.
    pub local: Time,
}

/// Во сколько раз размах у картинки меньше, чем у буквы: он считается от кадра, а не от кегля.
const PICTURE_SWEEP: f32 = 0.2;
/// На сколько процентов меняется размер и на сколько градусов качается клип при силе в сто
/// процентов. Человек правит саму силу.
const PULSE: f32 = 15.0;
const SWING: f32 = 12.0;

/// За сколько волна проходит по копиям, пока человек не поставил своё.
fn usual_crossing() -> Time {
    let usual = MotionParameter::Crossing.described().knob().default();
    seconds_of(f64::from(usual.number().unwrap_or_default()))
}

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
            ear: None,
            order: MoveOrder::FromCenter,
            crossing: usual_crossing(),
        }
    }

    /// То же движение, но под звук.
    #[must_use]
    pub fn heard_by(self, ear: Ear) -> Self {
        Self {
            ear: Some(ear),
            ..self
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
            Subject::Picture
            | Subject::Drawing
            | Subject::Graphic
            | Subject::Cloud
            | Subject::Group
            | Subject::Layer => PICTURE_SWEEP,
        };
        own * share * self.strength / 100.0
    }

    /// Куда отклонена часть `index`: туда-обратно по времени или вверх под звук.
    fn drive(&self, index: usize, clock: Clock) -> Drive {
        let Some(ear) = &self.ear else {
            let period = self.period.as_secs_f64().max(MIN_SECONDS);
            // Соседние части чуть отстают друг от друга.
            let turns = clock.passed.as_secs_f64() / period - index as f64 / 8.0;
            return Drive {
                sway: (turns * std::f64::consts::TAU).sin() as f32,
                tremble: 1.0,
                furthest: 1.0,
            };
        };
        self.pushed(ear.level_at(clock.local, index))
    }

    /// Куда клип отклонил звук такой силы.
    fn pushed(&self, level: f32) -> Drive {
        // Тишина — это покой, а размах тот же, что и у движения по времени: там клип ходит в обе
        // стороны, здесь — весь путь в одну.
        let push = 2.0 * level;
        Drive {
            sway: match self.kind {
                // В тишине клип приглушён, на удар вспыхивает.
                CycleKind::Blink => push - 1.0,
                // Подпрыгивает, а не проваливается.
                CycleKind::Wave => -push,
                CycleKind::Pulse | CycleKind::Swing | CycleKind::Shake => push,
            },
            tremble: push,
            furthest: 2.0,
        }
    }

    /// Позы от первой копии в очереди до последней: каждая следующая живёт чуть в прошлом.
    pub(super) fn copy_poses(&self, clock: Clock, actor: Actor, steps: usize) -> Vec<Pose> {
        let alone = Self {
            // Край кадра закрывает вся стена, а не каждая копия.
            edges: Edges::Bare,
            ..self.clone()
        };
        let last = steps.saturating_sub(1).max(1) as i64;
        let later = |time: Time, step: usize| {
            let lag = self.crossing.ticks() / last * step as i64;
            Time::from_ticks(time.ticks().saturating_sub(lag))
        };
        let clocks = (0..steps).map(|step| Clock {
            passed: later(clock.passed, step),
            local: later(clock.local, step),
        });
        let Some(ear) = &self.ear else {
            return clocks.map(|clock| alone.pose(0, clock, actor)).collect();
        };
        let levels = ear.levels_along(clocks.clone().map(|clock| clock.local));
        clocks
            .zip(levels)
            .map(|(clock, level)| alone.driven(self.pushed(level), 0, clock, actor))
            .collect()
    }

    /// Поза части `index` в этот момент.
    pub(super) fn pose(&self, index: usize, clock: Clock, actor: Actor) -> Pose {
        self.driven(self.drive(index, clock), index, clock, actor)
    }

    /// Поза, если движение отклонено именно так.
    fn driven(&self, drive: Drive, index: usize, clock: Clock, actor: Actor) -> Pose {
        let strength = self.strength / 100.0;
        let sweep = self.sweep(actor.subject);
        let mut pose = Pose::REST;
        match self.kind {
            CycleKind::Pulse => pose.scale = 100.0 + PULSE * strength * drive.sway,
            CycleKind::Wave => pose.y = sweep * drive.sway,
            CycleKind::Swing => pose.rotation = SWING * strength * drive.sway,
            CycleKind::Shake => {
                let [x, y] = self.jitter(index, clock.passed);
                let sweep = sweep * drive.tremble;
                (pose.x, pose.y) = (x * sweep, y * sweep);
            }
            CycleKind::Blink => {
                pose.opacity = 100.0 - 50.0 * strength.min(2.0) * (1.0 - drive.sway);
            }
        }
        pose.opacity = pose.opacity.clamp(0.0, 100.0);
        if self.edges == Edges::Bare {
            return pose;
        }
        // Увеличение постоянное, по самому большому размаху: иначе картинка ещё и дышала бы.
        let sweep = sweep * drive.furthest;
        let furthest = match self.kind {
            // Под звук картинка только растёт, и край ей не показать.
            CycleKind::Pulse if self.ear.is_some() => Pose::REST,
            CycleKind::Pulse => Pose {
                scale: 100.0 - PULSE * strength,
                ..Pose::REST
            },
            CycleKind::Swing => Pose {
                rotation: SWING * strength * drive.furthest,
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

    /// Случайное место от минус единицы до единицы: восемь новых за период, между ними переход
    /// плавный.
    fn jitter(&self, index: usize, passed: Time) -> [f32; 2] {
        let period = self.period.as_secs_f64().max(MIN_SECONDS);
        let steps = passed.as_secs_f64() / period * 8.0;
        let (step, share) = (steps.floor(), steps.fract() as f32);
        let place = |step: f64, axis: u64| {
            let seed = scramble(step as u64 * 2 + axis) ^ scramble(index as u64 + 77);
            (scramble(seed) % 2001) as f32 / 1000.0 - 1.0
        };
        [0, 1].map(|axis| {
            let (from, to) = (place(step, axis), place(step + 1.0, axis));
            from + (to - from) * share
        })
    }
}

/// Что толкает повторяющееся движение в один момент.
struct Drive {
    /// Отклонение: у движения по времени от минус единицы до единицы, под звук — до двух.
    sway: f32,
    /// Сила тряски.
    tremble: f32,
    /// Самое большое отклонение, какое бывает.
    furthest: f32,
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

essence::essence! {
    struct Travel { x, y, zoom, turn, edges }
}

inherits!(Travel { x, y, zoom, turn, edges; });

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
