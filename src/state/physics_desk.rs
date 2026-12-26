//! Физика в просмотре: какую ручку силы ведут по картинке.
use crate::model::{mask::MaskVector, project::Clip};

/// За что держат силу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForceHold {
    /// Остриё ветра или тяжести: куда и как сильно.
    Tip,
    /// Край круга, в котором сила действует.
    Edge,
    /// Остриё струи: куда она бьёт и как быстро.
    Jet,
    /// Край струи: её ширина.
    JetSide,
}

/// То, что под рукой. Каждый шаг считается от клипа, каким он был до жеста: ошибка не копится.
#[derive(Debug, Clone, PartialEq)]
pub struct ForceGrip {
    pub clip: Clip,
    pub hold: ForceHold,
    /// От руки до самой ручки, в точках кадра: ручка не прыгает к указателю.
    pub offset: MaskVector,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhysicsDesk {
    grip: Option<ForceGrip>,
}

impl PhysicsDesk {
    pub fn hold(&mut self, grip: ForceGrip) {
        self.grip = Some(grip);
    }

    pub const fn grip(&self) -> Option<&ForceGrip> {
        self.grip.as_ref()
    }

    pub fn release(&mut self) {
        self.grip = None;
    }
}
