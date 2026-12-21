//! Подтверждённые metadata материала без доступа исполнителя к MediaLibrary.
use crate::media::request::MediaPathError;
use crate::media::{MediaPath, ResolvedMediaSource};
use crate::model::media::{MediaContentKey, MediaSource, MediaStreams};
use crate::model::time::Time;

/// Content identity хранится отдельно: сравнение MediaSource для history
/// намеренно не учитывает сессионную revision, а runtime должен её различать.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackSource {
    content_key: MediaContentKey,
    name: String,
    streams: MediaStreams,
    duration: Time,
    resolved: ResolvedMediaSource,
}

/// Ошибка преобразования metadata сохраняет адрес материала и исходную причину.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotError {
    InvalidSourcePath {
        source: MediaContentKey,
        reason: MediaPathError,
    },
}

impl PlaybackSource {
    pub(super) fn snapshot(source: &MediaSource) -> Result<Self, SnapshotError> {
        let mut resolved = ResolvedMediaSource::new(source.id());
        // Отсутствующий path/geometry сохраняем как отсутствие; никакого fallback
        // к имени файла или размеру проекта при описании источника не добавляем.
        if let Some(path) = source.asset_path() {
            let path = MediaPath::new(path).map_err(|reason| SnapshotError::InvalidSourcePath {
                source: source.content_key(),
                reason,
            })?;
            resolved = resolved.with_asset_path(path);
        }
        if let Some(size) = source.frame_size() {
            resolved = resolved.with_video_frame_size(size);
        }
        Ok(Self {
            content_key: source.content_key(),
            name: source.name().to_owned(),
            streams: source.streams(),
            duration: source.duration(),
            resolved,
        })
    }

    /// Адрес конкретного содержимого, а не только библиотечного MediaId.
    pub fn content_key(&self) -> MediaContentKey {
        self.content_key
    }
    /// Подпись не используется как путь или codec metadata.
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Только действительно подтверждённые виды потоков; codec/index модель не хранит.
    pub fn streams(&self) -> MediaStreams {
        self.streams
    }
    /// Длительность исходного материала до clip trim/speed.
    pub fn duration(&self) -> Time {
        self.duration
    }
    /// Provider-safe metadata с явно отсутствующими path/video geometry.
    pub fn resolved(&self) -> &ResolvedMediaSource {
        &self.resolved
    }
}

impl std::fmt::Display for SnapshotError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidSourcePath { source, reason } => write!(
                formatter,
                "Invalid playback source path for {source:?}: {reason:?}"
            ),
        }
    }
}

impl std::error::Error for SnapshotError {}
