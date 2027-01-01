//! Движения клипа без ключей: как он появляется, что делает на экране и как уходит.
//!
//! Движение не трогает значений клипа. Оно отклоняет его от места, которое задали ручки и ключи,
//! и к концу появления возвращает ровно туда. Появление держится за начало клипа, уход — за конец,
//! поэтому подрезка и растяжка их не ломают.
mod during;
mod list;
mod movement;
mod parameter;
mod pose;
mod shift;
mod sketch;

pub use during::{Cycle, CycleKind, Edges, Travel, TravelPreset};
pub use list::{ClipMotions, UnitPoses};
pub use movement::{MoveOrder, MovePreset, Movement, TextUnit};
pub use parameter::MotionParameter;
pub use pose::Pose;
pub use shift::{PosedLook, Shift};
pub use sketch::{DrawStyle, Leaves, Sketch};

use super::{
    creative::EffectKind,
    ear::{Ear, EarParameter},
    ids::MotionId,
    settings::FrameSize,
    time::Time,
};
use crate::model::inherit::{Inherit, Way, pick};
use crate::model::weight::weighs;

/// Короче не бывает: иначе пришлось бы делить на ноль.
const MIN_SECONDS: f64 = 0.01;

fn seconds_of(seconds: f64) -> Time {
    Time::try_from_secs_f64(seconds).unwrap_or(Time::ZERO)
}

/// Перемешивает биты числа (splitmix64).
fn scramble(value: u64) -> u64 {
    let mut mixed = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

/// Что движется. От этого зависит, какие движения подходят и чем меряются расстояния.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Subject {
    /// Титр: движется по буквам, словам, строкам или целиком.
    Letters,
    /// Видео, фото, составной клип.
    Picture,
    /// Фигура: та же картинка, но её линия умеет рисоваться сама.
    Drawing,
    /// Составной клип: та же картинка, но фигуры внутри умеют рисоваться сами.
    Graphic,
    /// Частицы: движутся сами, а клип двигает всё облако. Рисовать линию или обрезать у них нечего.
    Cloud,
    /// Слой эффектов: своей картинки нет, меняется только сила.
    Layer,
    /// Группа: ведёт свои клипы, но размыть или сменить переходом ей нечего.
    Group,
}

impl Subject {
    /// Движется ли всё одной картинкой, как видео. Титр двигает буквы, у слоя картинки нет.
    pub const fn is_picture(self) -> bool {
        matches!(
            self,
            Self::Picture | Self::Drawing | Self::Graphic | Self::Cloud | Self::Group
        )
    }
}

/// Что движется и в кадре какой формы.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Actor {
    pub subject: Subject,
    /// Ширина кадра, делённая на высоту: от неё зависит, насколько повёрнутая картинка открывает
    /// край.
    aspect: f32,
    /// Повторён ли клип: тогда движения «по копиям» ведёт [`ClipMotions::turns_at`], а не картинка целиком.
    crowd: Crowd,
}

/// Как движутся копии одного клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopiesMove {
    Together,
    InTurn,
}

/// Один ли клип на картинке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crowd {
    Alone,
    Copied,
}

impl Actor {
    pub fn new(subject: Subject, frame: FrameSize) -> Self {
        Self {
            subject,
            aspect: frame.aspect_ratio(),
            crowd: Crowd::Alone,
        }
    }

    #[must_use]
    pub const fn among(self, crowd: Crowd) -> Self {
        Self { crowd, ..self }
    }

    /// Буквы края кадра не закрывают, поэтому его форма им не важна.
    const LETTERS: Self = Self {
        subject: Subject::Letters,
        aspect: 1.0,
        crowd: Crowd::Alone,
    };
}

/// Край клипа, у которого стоит движение.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Edge {
    In,
    Out,
}

essence::essence! {
    enum Edge { In, Out }
}

impl Edge {
    pub const BOTH: [Self; 2] = [Self::In, Self::Out];
}

/// Когда движение идёт.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MotionPlace {
    In,
    During,
    Out,
}

impl MotionPlace {
    pub const ALL: [Self; 3] = [Self::In, Self::During, Self::Out];

    pub const fn label(self) -> &'static str {
        match self {
            Self::In => "In",
            Self::During => "During",
            Self::Out => "Out",
        }
    }

    pub const fn edge(self) -> Option<Edge> {
        match self {
            Self::In => Some(Edge::In),
            Self::Out => Some(Edge::Out),
            Self::During => None,
        }
    }
}

impl From<Edge> for MotionPlace {
    fn from(edge: Edge) -> Self {
        match edge {
            Edge::In => Self::In,
            Edge::Out => Self::Out,
        }
    }
}

/// Имя движения, которое идёт под звук: чем именно оно двигает клип, видно по его ручкам.
pub const FOLLOW_SOUND: &str = "Follow sound";

#[derive(Debug, Clone, PartialEq)]
pub enum MotionKind {
    /// Клип приходит из позы или уходит в неё.
    Move {
        edge: Edge,
        movement: Movement,
    },
    /// Переход из каталога на свободном краю: растворение, шторка и любой другой.
    Join {
        edge: Edge,
        duration: Time,
        effect: EffectKind,
    },
    Cycle(Cycle),
    Travel(Travel),
}

essence::essence! {
    enum MotionKind {
        Move { edge, movement }, Join { edge, duration, effect }, Cycle(part), Travel(part),
    }
}

/// Ручки одного и того же движения сходятся по одной; ставшее другим берут целиком.
impl Inherit for MotionKind {
    fn inherited(&self, then: &Self, now: &Self, way: Way) -> Self {
        match (self, then, now) {
            (
                Self::Move { edge, movement },
                Self::Move {
                    edge: edge_then,
                    movement: then,
                },
                Self::Move {
                    edge: edge_now,
                    movement: now,
                },
            ) => Self::Move {
                edge: pick(edge, edge_then, edge_now),
                movement: movement.inherited(then, now, way),
            },
            (
                Self::Join {
                    edge,
                    duration,
                    effect,
                },
                Self::Join {
                    edge: edge_then,
                    duration: long_then,
                    effect: then,
                },
                Self::Join {
                    edge: edge_now,
                    duration: long_now,
                    effect: now,
                },
            ) => Self::Join {
                edge: pick(edge, edge_then, edge_now),
                duration: pick(duration, long_then, long_now),
                effect: effect.inherited(then, now, way),
            },
            (Self::Cycle(own), Self::Cycle(then), Self::Cycle(now)) => {
                Self::Cycle(own.inherited(then, now, way))
            }
            (Self::Travel(own), Self::Travel(then), Self::Travel(now)) => {
                Self::Travel(own.inherited(then, now, way))
            }
            _ => pick(self, then, now),
        }
    }
}

impl MotionKind {
    pub fn place(&self) -> MotionPlace {
        match self {
            Self::Move { edge, .. } | Self::Join { edge, .. } => (*edge).into(),
            Self::Cycle(_) | Self::Travel(_) => MotionPlace::During,
        }
    }

    /// Ведёт ли движение каждую копию клипа отдельно, когда они есть.
    pub fn goes_by_copies(&self) -> bool {
        match self {
            Self::Move { movement, .. } => movement.goes_by_copies(),
            Self::Cycle(cycle) => cycle.unit == TextUnit::Copy,
            Self::Join { .. } | Self::Travel(_) => false,
        }
    }

    /// Пускает движение по копиям одну за другой или снова двигает их все разом.
    pub fn go_by_copies(&mut self, turns: CopiesMove) {
        /// С таким перекрытием волну видно, а копии ещё движутся вместе с соседями. Человек правит его сам.
        const OVERLAP: f32 = 40.0;
        let (unit, order) = match self {
            Self::Move { movement, .. } => {
                if turns == CopiesMove::InTurn && movement.unit != TextUnit::Copy {
                    movement.overlap = OVERLAP;
                }
                (&mut movement.unit, &mut movement.order)
            }
            Self::Cycle(cycle) => (&mut cycle.unit, &mut cycle.order),
            Self::Join { .. } | Self::Travel(_) => return,
        };
        match turns {
            CopiesMove::InTurn if *unit != TextUnit::Copy => {
                *unit = TextUnit::Copy;
                *order = MoveOrder::FromCenter;
            }
            CopiesMove::InTurn => {}
            CopiesMove::Together => *unit = TextUnit::Whole,
        }
    }

    /// Имя для человека.
    pub fn label(&self, subject: Subject) -> &str {
        match self {
            Self::Move { movement, .. } => {
                MovePreset::nearest(movement, subject).map_or("Custom", MovePreset::label)
            }
            Self::Join { effect, .. } => effect.label(),
            Self::Cycle(cycle) if cycle.ear.is_some() => FOLLOW_SOUND,
            Self::Cycle(cycle) => cycle.kind.label(),
            Self::Travel(travel) => TravelPreset::nearest(travel).label(),
        }
    }

    /// Чем движение слушает звук. `None` — оно идёт само по себе.
    pub const fn ear(&self) -> Option<&Ear> {
        match self {
            Self::Cycle(cycle) => cycle.ear.as_ref(),
            Self::Move { .. } | Self::Join { .. } | Self::Travel(_) => None,
        }
    }

    pub(in crate::model) const fn ear_mut(&mut self) -> Option<&mut Ear> {
        match self {
            Self::Cycle(cycle) => cycle.ear.as_mut(),
            Self::Move { .. } | Self::Join { .. } | Self::Travel(_) => None,
        }
    }

    /// Сколько длится появление или уход. `None` — движение идёт весь клип.
    pub const fn length(&self) -> Option<Time> {
        match self {
            Self::Move { movement, .. } => Some(movement.duration),
            Self::Join { duration, .. } => Some(*duration),
            Self::Cycle(_) | Self::Travel(_) => None,
        }
    }

    #[must_use]
    pub fn with_length(mut self, length: Time) -> Self {
        match &mut self {
            Self::Move { movement, .. } => movement.duration = length,
            Self::Join { duration, .. } => *duration = length,
            Self::Cycle(_) | Self::Travel(_) => {}
        }
        self
    }

    /// Поза целой картинки в момент `local` клипа длиной `clip`: так движение рисует его плитка.
    pub fn pose_at(&self, local: Time, clip: Time, actor: Actor) -> Pose {
        self.alone().pose_at(local, clip, actor)
    }

    /// То же для титра: позы букв, слов или строк, смотря по чему он движется.
    pub fn letter_poses_at(
        &self,
        local: Time,
        clip: Time,
        count: impl Fn(TextUnit) -> usize,
    ) -> Vec<UnitPoses> {
        self.alone().poses_at(local, clip, Crowd::Alone, count)
    }

    fn alone(&self) -> ClipMotions {
        ClipMotions::new(vec![Motion::new(MotionId::from_value(0), self.clone())])
    }

    /// Может ли из-под этого движения показаться край кадра.
    pub fn may_bare_edges(&self) -> bool {
        match self {
            Self::Cycle(cycle) => cycle.kind != CycleKind::Blink,
            Self::Travel(_) => true,
            Self::Move { .. } | Self::Join { .. } => false,
        }
    }

    /// То же движение, но картинка остаётся своего размера, даже если покажется край кадра.
    #[must_use]
    pub fn with_bare_edges(mut self) -> Self {
        match &mut self {
            Self::Cycle(cycle) => cycle.edges = Edges::Bare,
            Self::Travel(travel) => travel.edges = Edges::Bare,
            Self::Move { .. } | Self::Join { .. } => {}
        }
        self
    }

    /// Подходит ли движение тому, что движется.
    pub fn suits(&self, subject: Subject) -> bool {
        match (subject, self) {
            (Subject::Drawing | Subject::Graphic, _) => true,
            // Рисовать сами себя буквы и видео не умеют.
            (Subject::Letters | Subject::Picture | Subject::Cloud, Self::Move { movement, .. }) => {
                movement.pose.drawn == Pose::REST.drawn
            }
            (Subject::Letters | Subject::Picture | Subject::Cloud, _) => true,
            (Subject::Group, Self::Move { movement, .. }) => {
                movement.pose.drawn == Pose::REST.drawn && movement.pose.blur == Pose::REST.blur
            }
            (Subject::Group, Self::Join { .. }) => false,
            (Subject::Group, _) => true,
            (Subject::Layer, Self::Move { movement, .. }) => movement.only_fades(),
            // Слой эффектов мигает своей силой: свечение вспыхивает под бит.
            (Subject::Layer, Self::Cycle(cycle)) => cycle.kind == CycleKind::Blink,
            (Subject::Layer, _) => false,
        }
    }

    /// Все ли числа настоящие: в файле может лежать что угодно.
    pub fn is_sound(&self) -> bool {
        let has_time = self.length().is_none_or(|length| length > Time::ZERO);
        let numbers = MotionParameter::ALL.into_iter();
        let ear = self.ear().into_iter();
        let ear = ear.flat_map(|ear| EarParameter::ALL.map(|one| one.read(ear)));
        has_time
            && numbers
                .filter_map(|one| one.read(self))
                .chain(ear)
                .all(f32::is_finite)
    }
}

/// Одно движение клипа.
#[derive(Debug, Clone, PartialEq)]
pub struct Motion {
    id: MotionId,
    kind: MotionKind,
    is_on: bool,
    /// Сколько движение шло до начала клипа: правая половина разрезанного клипа продолжает его с
    /// того же места.
    begun: Time,
}

essence::essence! {
    struct Motion { id, kind, is_on, begun }
}

impl Motion {
    pub const fn new(id: MotionId, kind: MotionKind) -> Self {
        Self {
            id,
            kind,
            is_on: true,
            begun: Time::ZERO,
        }
    }

    #[must_use]
    pub fn switched(self, is_on: bool) -> Self {
        Self { is_on, ..self }
    }

    #[must_use]
    pub fn begun_earlier(self, begun: Time) -> Self {
        Self { begun, ..self }
    }

    pub const fn id(&self) -> MotionId {
        self.id
    }

    pub const fn kind(&self) -> &MotionKind {
        &self.kind
    }

    pub(in crate::model) const fn kind_mut(&mut self) -> &mut MotionKind {
        &mut self.kind
    }

    pub(in crate::model) fn set_kind(&mut self, kind: MotionKind) {
        self.kind = kind;
    }

    pub const fn is_on(&self) -> bool {
        self.is_on
    }

    pub const fn begun(&self) -> Time {
        self.begun
    }

    pub fn place(&self) -> MotionPlace {
        self.kind.place()
    }
}

weighs!(Motion {
    heap: [kind],
    lists: [],
    plain: [id, is_on, begun],
    shared: [],
});

impl crate::model::weight::Weight for MotionKind {
    fn heap(&self) -> usize {
        match self {
            Self::Join { effect, .. } => effect.heap(),
            Self::Move { .. } | Self::Cycle(_) | Self::Travel(_) => 0,
        }
    }
}

#[cfg(test)]
mod tests;
