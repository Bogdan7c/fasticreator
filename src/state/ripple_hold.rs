//! Точка капели в просмотре: чью ведут рукой.
use crate::model::{
    ids::{ClipId, EffectId},
    mask::MaskVector,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RippleGrip {
    pub clip: ClipId,
    pub effect: EffectId,
    /// От руки до самой точки, в точках кадра: она не прыгает к указателю.
    pub offset: MaskVector,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RippleHold(Option<RippleGrip>);

impl RippleHold {
    pub const fn hold(&mut self, grip: RippleGrip) {
        self.0 = Some(grip);
    }

    pub const fn grip(&self) -> Option<RippleGrip> {
        self.0
    }

    pub const fn release(&mut self) {
        self.0 = None;
    }
}
