//! Подтверждённые metadata материала без доступа исполнителя к MediaLibrary.
use crate::media::request::MediaPathError;
use crate::media::{MediaPath, ResolvedMediaSource};
use crate::model::ids::MediaId;
use crate::model::media::{MediaContentKey, MediaSource, MediaStreams};
use crate::model::time::Time;
use document::file_stamp::ContentMark;
use std::path::Path;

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

/// Файл без пути: папки у каждого компьютера свои, а имя едет вместе с проектом.
pub(super) struct NamedFile {
    media: MediaId,
    name: Option<String>,
    /// Пока в файле то же, что увидели в первый раз, в отпечатке одно имя. А под прежним именем лежит другое — меняется и силуэт.
    replaced_by: Option<ContentMark>,
}

essence::essence! {
    struct NamedFile { media, name, replaced_by }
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

    /// Файл, каким его знают на любом компьютере.
    pub(super) fn named(&self) -> NamedFile {
        // Без `..`: о новом свойстве файла надо решить, меняет ли оно силуэт.
        let Self {
            // Номер файла за время работы программы.
            content_key: _,
            // Какие в нём потоки и сколько он длится, на одной картинке не видно.
            streams: _,
            duration: _,
            // Это свойство самого файла, а он назван.
            is_still: _,
            // Размер кадра и цвет — тоже.
            resolved,
            replaced_by,
        } = self;
        let path = resolved.asset_path();
        let name = path.and_then(|path| Path::new(path.as_str()).file_name());
        NamedFile {
            media: resolved.media(),
            name: name.map(|name| name.to_string_lossy().into_owned()),
            replaced_by: *replaced_by,
        }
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
