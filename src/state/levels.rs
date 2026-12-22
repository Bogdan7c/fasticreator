//! Громкость, которую показывают индикаторы: общая и каждой дорожки.
use crate::model::ids::TrackId;
use std::collections::HashMap;

/// Пик левого и правого каналов; 1 — предел цифрового звука.
pub type StereoPeaks = [f32; 2];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaybackLevels {
    pub output: StereoPeaks,
    /// На сколько децибел убавлено самое громкое место, чтобы звук не хрипел.
    pub reduction_db: f32,
    tracks: HashMap<TrackId, StereoPeaks>,
}

impl PlaybackLevels {
    pub fn new(
        output: StereoPeaks,
        reduction_db: f32,
        tracks: impl IntoIterator<Item = (TrackId, StereoPeaks)>,
    ) -> Self {
        Self {
            output,
            reduction_db,
            tracks: tracks.into_iter().collect(),
        }
    }

    /// Дорожка, о которой ничего не сказано, молчит.
    pub fn track(&self, track: TrackId) -> StereoPeaks {
        self.tracks.get(&track).copied().unwrap_or_default()
    }
}
