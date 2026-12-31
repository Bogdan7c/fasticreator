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
    /// Громкость на слух в LUFS: за три секунды и с начала игры.
    pub short_term: Option<f64>,
    pub integrated: Option<f64>,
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
            ..Self::default()
        }
    }

    pub fn with_loudness(self, short_term: Option<f64>, integrated: Option<f64>) -> Self {
        Self {
            short_term,
            integrated,
            ..self
        }
    }

    /// Дорожки, о которых есть что сказать, по порядку номеров.
    pub fn tracks(&self) -> Vec<(TrackId, StereoPeaks)> {
        let mut tracks: Vec<_> = self.tracks.iter().map(|(id, own)| (*id, *own)).collect();
        tracks.sort_unstable_by_key(|(id, _)| id.value());
        tracks
    }

    /// Дорожка, о которой ничего не сказано, молчит.
    pub fn track(&self, track: TrackId) -> StereoPeaks {
        self.tracks.get(&track).copied().unwrap_or_default()
    }
}
