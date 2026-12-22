//! Линия скорости на клипах: показана ли она и что с ней делает рука.
use crate::editor::speed_edit::SpeedGrip;
use crate::model::{ids::ClipId, time::Time};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeedDrag {
    pub clip: ClipId,
    pub grip: SpeedGrip,
    /// Где нажали: время таймлайна и высота на экране.
    pub pressed_at: Time,
    pub pressed_y: f32,
    /// Точек экрана в секунде на момент нажатия. Правка меняет длину монтажа, и вписанный
    /// таймлайн иначе уезжал бы из-под руки.
    pub pixels_per_second: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SpeedLine {
    shown: bool,
    drag: Option<SpeedDrag>,
}

impl SpeedLine {
    pub const fn is_shown(&self) -> bool {
        self.shown
    }

    pub const fn show(&mut self) {
        self.shown = true;
    }

    /// Спрятанную линию рука больше не держит.
    pub const fn toggle(&mut self) {
        self.shown = !self.shown;
        self.drag = None;
    }

    pub const fn drag(&self) -> Option<SpeedDrag> {
        self.drag
    }

    pub const fn hold(&mut self, drag: SpeedDrag) {
        self.drag = Some(drag);
    }

    pub const fn release(&mut self) {
        self.drag = None;
    }

    pub(super) fn frozen_scale(&self) -> Option<f32> {
        self.drag.map(|drag| drag.pixels_per_second)
    }
}
