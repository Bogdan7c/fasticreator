//! Запись движения рукой: взведена ли она, у какого клипа и что уже снято.
//!
//! Взведённая запись ничего не пишет, пока человек не взялся за клип или ползунок. Случайной записи
//! поэтому не бывает, а нажимать «старт» и бежать к мыши не нужно.
use crate::preferences::touched::Touched;
use crate::{
    model::{ids::ClipId, mask::MaskVector, time::Time},
    preferences::RecordingSettings,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordingDesk {
    armed: Option<ClipId>,
    /// Держат ли сейчас ползунок инспектора.
    holds_knob: bool,
    take: Option<TakeView>,
    /// Настройки, с которыми пойдёт следующий дубль.
    pub settings: RecordingSettings,
}

/// Что показать об идущем дубле.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TakeView {
    pub length: Time,
    /// Путь клипа за дубль.
    pub trail: Vec<MaskVector>,
}

/// Чего просит инспектор.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RecordRequest {
    Arm(ClipId),
    Disarm,
    Settings(Touched<RecordingSettings>),
}

impl RecordingDesk {
    pub const fn armed(&self) -> Option<ClipId> {
        self.armed
    }

    pub const fn arm(&mut self, clip: ClipId) {
        self.armed = Some(clip);
    }

    pub const fn disarm(&mut self) {
        self.armed = None;
    }

    /// Взводили запись для клипа прежнего проекта. Настройки дубля — выбор человека, они остаются.
    pub fn forget_project(&mut self) {
        *self = Self {
            settings: self.settings,
            ..Self::default()
        };
    }

    pub const fn holds_knob(&self) -> bool {
        self.holds_knob
    }

    pub const fn take_knob(&mut self) {
        self.holds_knob = true;
    }

    pub const fn release_knob(&mut self) {
        self.holds_knob = false;
    }

    pub const fn take(&self) -> Option<&TakeView> {
        self.take.as_ref()
    }

    pub fn show_take(&mut self, take: Option<TakeView>) {
        self.take = take;
    }
}
