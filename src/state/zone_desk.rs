//! Зоны копий в просмотре: какая открыта и какую ручку тянут.
use crate::model::{copies::ZoneNumber, ids::ClipId, mask::MaskVector, project::Clip};

/// За что зону держат.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneHold {
    Middle,
    /// Край: до него зона действует.
    Edge,
    /// Граница, от которой зона начинает затухать.
    Soft,
}

/// Зона под рукой. Каждый шаг считается от клипа, каким он был до жеста: ошибка не копится.
#[derive(Debug, Clone, PartialEq)]
pub struct ZoneGrip {
    pub clip: Clip,
    pub zone: ZoneNumber,
    pub hold: ZoneHold,
    /// От руки до самой ручки, в точках кадра: ручка не прыгает к указателю.
    pub offset: MaskVector,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ZoneDesk {
    chosen: Option<(ClipId, ZoneNumber)>,
    grip: Option<ZoneGrip>,
}

impl ZoneDesk {
    pub(super) fn choose(&mut self, clip: ClipId, zone: ZoneNumber) {
        self.chosen = Some((clip, zone));
    }

    /// Открытая зона клипа. Пока ни одну не выбрали, это первая: пустой раздел ничего не сказал бы.
    pub fn open_of(&self, clip: &Clip) -> Option<ZoneNumber> {
        let copies = clip.copies()?;
        let chosen = self.chosen.filter(|(owner, _)| *owner == clip.id());
        let chosen = chosen.map(|(_, zone)| zone);
        let is_known = |zone: &ZoneNumber| copies.zones().any(|known| known == *zone);
        chosen.filter(is_known).or_else(|| copies.zones().next())
    }

    pub(super) fn hold(&mut self, grip: ZoneGrip) {
        self.choose(grip.clip.id(), grip.zone);
        self.grip = Some(grip);
    }

    pub const fn grip(&self) -> Option<&ZoneGrip> {
        self.grip.as_ref()
    }

    pub fn release(&mut self) {
        self.grip = None;
    }
}
