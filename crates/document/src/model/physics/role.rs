//! Что клип делает в физике.
use super::{PhysicsKnob, choice};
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
    /// Графика сама не участвует, а то, что в ней лежит, падает вместе со всем, что вокруг неё.
    Inside,
    /// Линия, которая держит то, к чему привязаны её концы.
    Link(LinkKind),
    /// Точка на картинке, которая скрепляет предметы под собой.
    Joint(JointKind),
    Force(ForceKind),
    /// Вода, песок, снег: льётся из источника и толкается со всеми.
    Matter(MatterKind),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MatterKind {
    Water,
    Honey,
    Jelly,
    Clay,
    Sand,
    Snow,
    Smoke,
    Fire,
}

essence::essence! {
    enum MatterKind { Water, Honey, Jelly, Clay, Sand, Snow, Smoke, Fire }
}

/// На чём может стоять роль.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleGround {
    /// Клип с картинкой.
    Picture,
    /// Графика, внутри которой есть кому падать.
    Contents,
    /// Незамкнутая линия.
    Line,
    /// Клип без картинки: сила, шарнир.
    Nothing,
    /// Клип, вся картинка которого — это вещество.
    Matter,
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

impl MatterKind {
    pub const ALL: [Self; 8] = [
        Self::Water,
        Self::Honey,
        Self::Jelly,
        Self::Clay,
        Self::Sand,
        Self::Snow,
        Self::Smoke,
        Self::Fire,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Water => "Water",
            Self::Honey => "Honey",
            Self::Jelly => "Jelly",
            Self::Clay => "Clay",
            Self::Sand => "Sand",
            Self::Snow => "Wet snow",
            Self::Smoke => "Smoke",
            Self::Fire => "Fire",
        }
    }

    /// Видно ли в нём каждую крупинку. Остальное сливается в одну поверхность.
    pub const fn is_grainy(self) -> bool {
        matches!(self, Self::Sand | Self::Snow)
    }

    /// Дым и огонь: не крупинки, а воздух, который ими окрашен.
    pub const fn is_gas(self) -> bool {
        matches!(self, Self::Smoke | Self::Fire)
    }

    /// Значение ручки, с которого оно начинает, если у него оно своё.
    pub(super) fn usual(self, knob: PhysicsKnob) -> Option<KnobValue> {
        if knob == PhysicsKnob::Tint {
            return Some(self.usual_tint());
        }
        // Дым и пламя идут вверх, источник у пламени шире, краёв кадра они не замечают, а сетка у них дешевле водяной.
        let (width, speed, sides) = match self {
            Self::Smoke => (110.0, 250.0, [400.0, 60.0]),
            Self::Fire => (320.0, 120.0, [600.0, 40.0]),
            _ => return None,
        };
        Some(match knob {
            PhysicsKnob::Aim => KnobValue::Number(-90.0),
            PhysicsKnob::JetWidth => KnobValue::Number(width),
            PhysicsKnob::JetSpeed => KnobValue::Number(speed),
            PhysicsKnob::BoxSides => KnobValue::Vector2(sides),
            PhysicsKnob::Detail => KnobValue::Number(180.0),
            PhysicsKnob::Edges => choice("none"),
            _ => return None,
        })
    }

    /// Цвет, с которого оно начинает.
    fn usual_tint(self) -> KnobValue {
        let [red, green, blue] = match self {
            Self::Water => [0x2f, 0x8f, 0xe8],
            Self::Honey => [0xf0, 0xa0, 0x1e],
            Self::Jelly => [0xe8, 0x3e, 0x6d],
            Self::Clay => [0xb8, 0x6b, 0x4b],
            Self::Sand => [0xe0, 0xb4, 0x6e],
            Self::Snow => [0xf4, 0xf8, 0xff],
            Self::Smoke => [0xd2, 0xd6, 0xdc],
            Self::Fire => [0xff, 0x7a, 0x1c],
        }
        .map(|part: u8| f32::from(part) / 255.0);
        KnobValue::Color([red, green, blue, 1.0])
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
            Self::Inside,
        ];
        bodies
            .into_iter()
            .chain(LinkKind::ALL.map(Self::Link))
            .chain(JointKind::ALL.map(Self::Joint))
            .chain(ForceKind::ALL.map(Self::Force))
            .chain(MatterKind::ALL.map(Self::Matter))
    }

    /// Имя значения ручки «Acts as».
    const fn name(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Soft => "soft",
            Self::Cloth => "cloth",
            Self::Brittle => "brittle",
            Self::Obstacle => "obstacle",
            Self::Inside => "inside",
            Self::Link(LinkKind::Rope) => "rope",
            Self::Link(LinkKind::Spring) => "spring",
            Self::Joint(JointKind::Hinge) => "hinge",
            Self::Joint(JointKind::Motor) => "motor",
            Self::Force(ForceKind::Gravity) => "gravity",
            Self::Force(ForceKind::Wind) => "wind",
            Self::Force(ForceKind::Vortex) => "vortex",
            Self::Force(ForceKind::Push) => "push",
            Self::Force(ForceKind::Pull) => "pull",
            Self::Matter(MatterKind::Water) => "water",
            Self::Matter(MatterKind::Honey) => "honey",
            Self::Matter(MatterKind::Jelly) => "jelly",
            Self::Matter(MatterKind::Clay) => "clay",
            Self::Matter(MatterKind::Sand) => "sand",
            Self::Matter(MatterKind::Snow) => "snow",
            Self::Matter(MatterKind::Smoke) => "smoke",
            Self::Matter(MatterKind::Fire) => "fire",
        }
    }

    pub fn value(self) -> KnobValue {
        choice(self.name())
    }

    pub fn named(name: &str) -> Self {
        let mut all = Self::all();
        all.find(|role| role.name() == name).unwrap_or(Self::Solid)
    }

    pub const fn ground(self) -> RoleGround {
        match self {
            Self::Solid | Self::Soft | Self::Cloth | Self::Brittle | Self::Obstacle => {
                RoleGround::Picture
            }
            Self::Inside => RoleGround::Contents,
            Self::Link(_) => RoleGround::Line,
            Self::Joint(_) | Self::Force(_) => RoleGround::Nothing,
            Self::Matter(_) => RoleGround::Matter,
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
