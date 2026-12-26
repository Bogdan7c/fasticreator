//! Что клип делает в физике.
use super::choice;
use property::KnobValue;

/// Что клип делает с миром вокруг.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhysicsRole {
    /// Падает, катится и сталкивается.
    Solid,
    /// То же, но мнётся и возвращается к своей форме.
    Soft,
    /// Ткань: висит, летит на ветру и ложится складками.
    Cloth,
    /// Падает целым, а от сильного удара разлетается на осколки.
    Brittle,
    /// Сам не падает, но сквозь него не пройти. Едет он — толкает.
    Obstacle,
    /// Линия, которая держит то, к чему привязаны её концы.
    Link(LinkKind),
    /// Точка на картинке, которая скрепляет предметы под собой.
    Joint(JointKind),
    Force(ForceKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkKind {
    Rope,
    Spring,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JointKind {
    Hinge,
    /// Шарнир, который сам крутит.
    Motor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ForceKind {
    Gravity,
    Wind,
    Vortex,
    Push,
    Pull,
}

/// На чём может стоять роль.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleGround {
    /// Клип с картинкой.
    Picture,
    /// Незамкнутая линия.
    Line,
    /// Клип без картинки: сила, шарнир.
    Nothing,
}

impl LinkKind {
    pub const ALL: [Self; 2] = [Self::Rope, Self::Spring];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rope => "Rope",
            Self::Spring => "Spring",
        }
    }
}

impl JointKind {
    pub const ALL: [Self; 2] = [Self::Hinge, Self::Motor];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Hinge => "Hinge",
            Self::Motor => "Motor",
        }
    }
}

impl ForceKind {
    pub const ALL: [Self; 5] = [
        Self::Gravity,
        Self::Wind,
        Self::Vortex,
        Self::Push,
        Self::Pull,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Gravity => "Gravity",
            Self::Wind => "Wind",
            Self::Vortex => "Vortex",
            Self::Push => "Push away",
            Self::Pull => "Pull in",
        }
    }

    /// Действует ли сила во всём кадре. Остальные живут в круге.
    pub const fn is_everywhere(self) -> bool {
        matches!(self, Self::Gravity | Self::Wind)
    }
}

impl PhysicsRole {
    /// Все роли, силы — в конце.
    fn all() -> impl Iterator<Item = Self> {
        let bodies = [
            Self::Solid,
            Self::Soft,
            Self::Cloth,
            Self::Brittle,
            Self::Obstacle,
        ];
        bodies
            .into_iter()
            .chain(LinkKind::ALL.map(Self::Link))
            .chain(JointKind::ALL.map(Self::Joint))
            .chain(ForceKind::ALL.map(Self::Force))
    }

    /// Имя значения ручки «Acts as».
    const fn name(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Soft => "soft",
            Self::Cloth => "cloth",
            Self::Brittle => "brittle",
            Self::Obstacle => "obstacle",
            Self::Link(LinkKind::Rope) => "rope",
            Self::Link(LinkKind::Spring) => "spring",
            Self::Joint(JointKind::Hinge) => "hinge",
            Self::Joint(JointKind::Motor) => "motor",
            Self::Force(ForceKind::Gravity) => "gravity",
            Self::Force(ForceKind::Wind) => "wind",
            Self::Force(ForceKind::Vortex) => "vortex",
            Self::Force(ForceKind::Push) => "push",
            Self::Force(ForceKind::Pull) => "pull",
        }
    }

    pub fn value(self) -> KnobValue {
        choice(self.name())
    }

    pub(super) fn named(name: &str) -> Self {
        let mut all = Self::all();
        all.find(|role| role.name() == name).unwrap_or(Self::Solid)
    }

    pub const fn ground(self) -> RoleGround {
        match self {
            Self::Solid | Self::Soft | Self::Cloth | Self::Brittle | Self::Obstacle => {
                RoleGround::Picture
            }
            Self::Link(_) => RoleGround::Line,
            Self::Joint(_) | Self::Force(_) => RoleGround::Nothing,
        }
    }

    /// Падает ли клип с этой ролью сам.
    pub const fn falls(self) -> bool {
        matches!(self, Self::Solid | Self::Soft | Self::Cloth | Self::Brittle)
    }

    /// Мнётся ли его картинка: такую рисуют по узелкам, а не целиком.
    pub const fn is_limp(self) -> bool {
        matches!(self, Self::Soft | Self::Cloth)
    }
}
