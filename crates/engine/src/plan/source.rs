//! Подтверждённые metadata материала без доступа исполнителя к MediaLibrary.
use crate::media::request::MediaPathError;
use crate::media::{MediaPath, ResolvedMediaSource};
use crate::model::media::{MediaContentKey, MediaSource, MediaStreams};
use crate::model::time::Time;
use document::file_stamp::ContentMark;

/// Content identity хранится отдельно: сравнение MediaSource для history
/// намеренно не учитывает сессионную revision, а runtime должен её различать.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackSource {
    content_key: MediaContentKey,
    streams: MediaStreams,
    duration: Time,
    is_still: bool,
    resolved: ResolvedMediaSource,
    /// Примета содержимого, если файл уже не тот, каким его увидели впервые.
    replaced_by: Option<ContentMark>,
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
        let mut resolved =
            ResolvedMediaSource::of_content(source.content_key()).with_color(source.color());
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
            streams: source.streams(),
            duration: source.duration(),
            is_still: source.is_still(),
            resolved,
            replaced_by: source.replaced_by(),
        })
    }

    /// Адрес конкретного содержимого, а не только библиотечного MediaId.
    pub fn content_key(&self) -> MediaContentKey {
        self.content_key
    }
    /// Только действительно подтверждённые виды потоков; codec/index модель не хранит.
    pub fn streams(&self) -> MediaStreams {
        self.streams
    }
    /// Длительность исходного материала до clip trim/speed.
    pub fn duration(&self) -> Time {
        self.duration
    }
    /// Снимок ли это: у него один кадр на всё время.
    pub fn is_still(&self) -> bool {
        self.is_still
    }
    /// Каким стал файл, который подменили под прежним именем. `None` — в нём то же, что и в первый раз, или его ещё не смотрели.
    pub(super) fn replaced_by(&self) -> Option<ContentMark> {
        self.replaced_by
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
