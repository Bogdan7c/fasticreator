//! Булавки в просмотре: чью картинку прикалывают, какая булавка выбрана и какую тянут.
use crate::model::{ids::ClipId, mask::MaskVector, pins::PinNumber, project::Clip};

/// Булавка под рукой. Каждый шаг считается от клипа, каким он был до жеста: ошибка не копится.
#[derive(Debug, Clone, PartialEq)]
pub struct PinGrip {
    pub pin: PinNumber,
    pub clip: Clip,
    /// От руки до самой булавки, в точках кадра: булавка не прыгает к указателю.
    pub offset: MaskVector,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PinTool {
    clip: Option<ClipId>,
    chosen: Option<PinNumber>,
    grip: Option<PinGrip>,
}

impl PinTool {
    pub fn open(&mut self, clip: ClipId) {
        if self.clip != Some(clip) {
            *self = Self {
                clip: Some(clip),
                ..Self::default()
            };
        }
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub const fn clip(&self) -> Option<ClipId> {
        self.clip
    }

    pub const fn chosen(&self) -> Option<PinNumber> {
        self.chosen
    }

    pub(super) fn choose(&mut self, pin: Option<PinNumber>) {
        self.chosen = pin;
    }

    pub(super) fn hold(&mut self, grip: PinGrip) {
        self.chosen = Some(grip.pin);
        self.grip = Some(grip);
    }

    pub const fn grip(&self) -> Option<&PinGrip> {
        self.grip.as_ref()
    }

    pub fn release(&mut self) {
        self.grip = None;
    }
}
