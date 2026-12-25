//! Что предложить движению, которое только начинает идти под звук.
use crate::model::{ear::PitchBorders, ids::TrackId};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MotionSound {
    /// Где кончается бас и начинаются верхи.
    pub borders: PitchBorders,
    /// Дорожки открытого монтажа, на которых играет музыка.
    pub music: Vec<TrackId>,
}
