//! Что рука держит, когда меняет громкость: линию на клипе или ползунок дорожки.
use crate::editor::volume_edit::VolumeGrip;
use crate::model::{
    ids::{ClipId, TrackId},
    time::Time,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeLineDrag {
    pub clip: ClipId,
    pub grip: VolumeGrip,
    /// Кусочек линии, за который взялись: сама линия под рукой делится на них заново.
    pub handle: egui::Id,
    /// Где нажали: время таймлайна и место на экране.
    pub pressed_at: Time,
    pub pressed: egui::Pos2,
}

/// Чей это ползунок.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FaderTarget {
    Volume(TrackId),
    Balance(TrackId),
    Master,
}

impl FaderTarget {
    /// Имя языка, которым ползунок правит проект.
    pub const fn leads_to(self) -> &'static [&'static str] {
        match self {
            Self::Volume(_) => &["track.set_volume"],
            Self::Balance(_) => &["track.set_balance"],
            Self::Master => &["project.set"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SoundDrag {
    Line(VolumeLineDrag),
    Fader {
        target: FaderTarget,
        pressed: egui::Pos2,
    },
}

/// Линию взяли, но куда потянут, ещё не видно: вверх и вниз — это громкость, вбок — сам клип.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UndecidedGrip {
    pub clip: ClipId,
    pub handle: egui::Id,
}

/// Рука одна, поэтому и протяжка одна.
#[derive(Debug, Clone, Copy, Default)]
pub struct SoundHand {
    drag: Option<SoundDrag>,
    undecided: Option<UndecidedGrip>,
}

impl SoundHand {
    pub const fn hold(&mut self, drag: SoundDrag) {
        self.drag = Some(drag);
        self.undecided = None;
    }

    pub const fn touch(&mut self, grip: UndecidedGrip) {
        self.undecided = Some(grip);
    }

    pub const fn undecided(&self) -> Option<UndecidedGrip> {
        self.undecided
    }

    pub const fn release(&mut self) {
        self.drag = None;
        self.undecided = None;
    }

    /// Открыт ли этой рукой жест документа.
    pub const fn is_busy(&self) -> bool {
        self.drag.is_some()
    }

    pub const fn line(&self) -> Option<VolumeLineDrag> {
        match self.drag {
            Some(SoundDrag::Line(drag)) => Some(drag),
            _ => None,
        }
    }

    /// Едет ли в руке точка линии: только её двигают ещё и по времени.
    pub fn moves_in_time(&self) -> bool {
        self.line()
            .is_some_and(|drag| matches!(drag.grip, VolumeGrip::Point(_)))
    }

    /// Мышь отпустили, так и не потянув: выбирать, куда тянули, больше не из чего.
    pub const fn forget_undecided(&mut self) {
        self.undecided = None;
    }

    /// Где взялись за этот ползунок. `None` — его не держат.
    pub fn fader(&self, wanted: FaderTarget) -> Option<egui::Pos2> {
        match self.drag {
            Some(SoundDrag::Fader { target, pressed }) if target == wanted => Some(pressed),
            _ => None,
        }
    }
}
