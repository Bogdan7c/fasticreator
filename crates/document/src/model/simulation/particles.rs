//! Имена ручек частиц и то, что стоит за их значениями.
use super::ForceKnob;
use property::{Id, Knob, description};
use std::sync::LazyLock;

/// Описания в том же порядке, что в `knobs.toml`.
#[expect(clippy::panic, reason = "описания и имена встроены и проверены тестом")]
static KNOBS: LazyLock<Vec<Knob>> = LazyLock::new(|| {
    description::read_list(include_str!("knobs.toml"))
        .unwrap_or_else(|error| panic!("описание частиц не читается: {error}"))
});

/// Чем управляет ручка частиц. Порядок тот же, что в `knobs.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleKnob {
    Amount,
    Size,
    Speed,
    Wind,
    WindTurn,
    Flutter,
    Kind,
    OwnSize,
    SizeRandom,
    SizeEnd,
    Coloring,
    Colors,
    Softness,
    Stretch,
    Spin,
    Tumble,
    Origin,
    Place,
    Sides,
    Turn,
    Wraps,
    Rate,
    Burst,
    BurstEvery,
    Earlier,
    Course,
    Spread,
    OwnSpeed,
    SpeedRandom,
    Gravity,
    Drag,
    /// Насколько частиц касаются силы монтажа.
    Feels,
    FlutterSize,
    FlutterPace,
    Life,
    LifeRandom,
    FadeIn,
    FadeOut,
    Depth,
    DepthBlur,
    Camera,
    Seed,
    Landing,
    Catch,
    Stands,
    StayTime,
    MeltTime,
    Bounce,
    Grip,
    Push,
    Heap,
    Trail,
}

impl ParticleKnob {
    pub fn knob(self) -> &'static Knob {
        &KNOBS[self as usize]
    }

    pub fn id(self) -> Id {
        self.knob().id()
    }

    pub fn all() -> &'static [Knob] {
        &KNOBS
    }

    /// Описание ручки самих частиц, без сил.
    pub(super) fn described(id: Id) -> Option<&'static Knob> {
        KNOBS.iter().find(|knob| knob.id() == id)
    }

    /// Описание ручки частиц или любой силы.
    pub fn any(id: Id) -> Option<&'static Knob> {
        Self::described(id).or_else(|| ForceKnob::from_id(id).map(|(_, knob)| knob.knob()))
    }

    /// Название для списка ключей: там не видно, чья это ручка.
    pub fn label(id: Id) -> Option<String> {
        if let Some((force, knob)) = ForceKnob::from_id(id) {
            return Some(format!("{}: {}", force.label(), knob.knob().name()));
        }
        let knob = Self::described(id)?;
        Some(knob.name().to_owned())
    }
}

/// Откуда летят частицы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleOrigin {
    Point,
    Line,
    Ellipse,
    Box,
    /// Край чужого клипа.
    Edge,
    /// Всё, что внутри него.
    Inside,
    /// Места, где чужой клип обо что-то стукнулся.
    Hits,
}

impl ParticleOrigin {
    pub fn named(id: Id) -> Self {
        match id.as_str() {
            "point" => Self::Point,
            "ellipse" => Self::Ellipse,
            "box" => Self::Box,
            "edge" => Self::Edge,
            "inside" => Self::Inside,
            "hits" => Self::Hits,
            _ => Self::Line,
        }
    }

    /// Нужен ли такому источнику чужой клип.
    pub const fn needs_clip(self) -> bool {
        matches!(self, Self::Edge | Self::Inside | Self::Hits)
    }
}

/// Что частица делает, когда касается предмета.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleLanding {
    Stays,
    Melts,
    Bounces,
}

impl ParticleLanding {
    pub fn named(id: Id) -> Self {
        match id.as_str() {
            "melts" => Self::Melts,
            "bounces" => Self::Bounces,
            _ => Self::Stays,
        }
    }
}

/// Чем нарисована каждая частица.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleShape {
    Soft,
    Disc,
    Square,
    Flake,
    Ring,
    Spark,
    Picture,
}

impl ParticleShape {
    pub fn named(id: Id) -> Self {
        match id.as_str() {
            "disc" => Self::Disc,
            "square" => Self::Square,
            "flake" => Self::Flake,
            "ring" => Self::Ring,
            "spark" => Self::Spark,
            "picture" => Self::Picture,
            _ => Self::Soft,
        }
    }
}
