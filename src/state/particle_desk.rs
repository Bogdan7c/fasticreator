//! Частицы в просмотре: какая сила открыта и что тянут на картинке.
use crate::model::{
    ids::{ClipId, MaskId},
    mask::MaskVector,
    project::{Clip, PictureSpot},
    simulation::ForceNumber,
};

/// За что держат рукой.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleHold {
    /// Середина источника.
    Source,
    /// Угол или конец источника.
    SourceEdge,
    /// Остриё ветра.
    Wind,
    /// Середина силы.
    Force(ForceNumber),
    /// Край силы, а у вентилятора — ещё и куда он дует.
    ForceEdge(ForceNumber),
}

/// То, что под рукой. Каждый шаг считается от клипа, каким он был до жеста: ошибка не копится.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleGrip {
    pub clip: Clip,
    pub hold: ParticleHold,
    /// От руки до самой ручки, в точках кадра: ручка не прыгает к указателю.
    pub offset: MaskVector,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParticleDesk {
    chosen: Option<(ClipId, ForceNumber)>,
    grip: Option<ParticleGrip>,
    /// Края вырезанных предметов, с которыми встречаются частицы выделенного клипа.
    pub silhouettes: Silhouettes,
}

/// Замкнутые линии в точках кадра и то, для чего их посчитали.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Silhouettes {
    /// Клип и один из краёв его предмета.
    pub lines: Vec<(ClipId, Vec<MaskVector>)>,
    /// Чьи это маски, где их картинки в кадре и какая по счёту работа их последней меняла.
    pub key: Option<(Vec<(MaskId, PictureSpot)>, u64)>,
}

impl ParticleDesk {
    pub(super) fn choose(&mut self, clip: ClipId, force: ForceNumber) {
        self.chosen = Some((clip, force));
    }

    /// Открытая сила клипа. Пока ни одну не выбрали, это первая.
    pub fn open_of(&self, clip: &Clip) -> Option<ForceNumber> {
        let simulation = clip.simulation()?;
        let chosen = self.chosen.filter(|(owner, _)| *owner == clip.id());
        let chosen = chosen.map(|(_, force)| force);
        let is_known = |force: &ForceNumber| simulation.forces().any(|known| known == *force);
        chosen
            .filter(is_known)
            .or_else(|| simulation.forces().next())
    }

    pub(super) fn hold(&mut self, grip: ParticleGrip) {
        if let ParticleHold::Force(force) | ParticleHold::ForceEdge(force) = grip.hold {
            self.choose(grip.clip.id(), force);
        }
        self.grip = Some(grip);
    }

    pub const fn grip(&self) -> Option<&ParticleGrip> {
        self.grip.as_ref()
    }

    pub fn release(&mut self) {
        self.grip = None;
    }
}
