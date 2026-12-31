//! Полки кеша: что на какой лежит и как она называется.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Что лежит в кеше.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum CacheKind {
    CleanVoices,
    /// Маски вырезанных предметов.
    Cutouts,
    #[serde(rename = "veils")]
    Covers,
    CameraMotion,
    /// Края кадров из соседних.
    Edges,
    /// Файлы, из которых убран шум.
    CleanFootage,
    /// Файлы, которым прибавили деталей.
    DetailedFootage,
    /// Кадры, нарисованные между кадрами файла.
    SmoothFrames,
    /// Готовые кадры монтажа.
    Frames,
    /// Кадры для проверки по исходникам.
    Originals,
    /// Лёгкие копии тяжёлых файлов.
    Proxies,
    Transcripts,
    /// Физика, посчитанная впрок.
    Physics,
}

impl CacheKind {
    pub const ALL: [Self; 13] = [
        Self::CleanVoices,
        Self::Cutouts,
        Self::Covers,
        Self::CameraMotion,
        Self::Edges,
        Self::CleanFootage,
        Self::DetailedFootage,
        Self::SmoothFrames,
        Self::Frames,
        Self::Originals,
        Self::Proxies,
        Self::Transcripts,
        Self::Physics,
    ];

    /// Имя папки внутри кеша.
    pub const fn folder(self) -> &'static str {
        match self {
            Self::CleanVoices => "clean-voices",
            Self::Cutouts => "cutouts",
            Self::Covers => "veils",
            Self::CameraMotion => "camera-motion",
            Self::Edges => "edges",
            Self::CleanFootage => "clean-footage",
            Self::DetailedFootage => "detailed-footage",
            Self::SmoothFrames => "smooth-frames",
            Self::Frames => "frames",
            Self::Originals => "originals",
            Self::Proxies => "proxies",
            Self::Transcripts => "transcripts",
            Self::Physics => "physics",
        }
    }

    /// Берёт ли отсюда экспорт. Он — другая программа: полок этой не видит, а маски и накидки дописывает на них и сам.
    pub const fn is_used_by_export(self) -> bool {
        !matches!(
            self,
            Self::Frames | Self::Originals | Self::Proxies | Self::Transcripts
        )
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::CleanVoices => "Clean voices",
            Self::Cutouts => "Object masks",
            Self::Covers => "Objects in front of titles",
            Self::CameraMotion => "Camera motion",
            Self::Edges => "Filled edges",
            Self::CleanFootage => "Clean footage",
            Self::DetailedFootage => "Detailed footage",
            Self::SmoothFrames => "Smooth frames",
            Self::Frames => "Rendered frames",
            Self::Originals => "Checks from originals",
            Self::Proxies => "Proxies",
            Self::Transcripts => "Recognized speech",
            Self::Physics => "Prepared physics",
        }
    }
}
