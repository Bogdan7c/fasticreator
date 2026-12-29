//! Страницы окна настроек. Лежат ниже самого окна: страницу называет описание настройки.
use serde::Serialize;

/// Страница окна настроек. Чужой программе она говорит, где человек найдёт ту же ручку.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsPage {
    #[default]
    General,
    Timeline,
    Playback,
    RenderCache,
    Proxies,
    Storage,
    Tracking,
    ObjectMasks,
    Noise,
    Detail,
    SmoothMotion,
    Connections,
    Diagnostics,
}

impl SettingsPage {
    pub const ALL: [Self; 13] = [
        Self::General,
        Self::Timeline,
        Self::Playback,
        Self::RenderCache,
        Self::Proxies,
        Self::Storage,
        Self::Tracking,
        Self::ObjectMasks,
        Self::Noise,
        Self::Detail,
        Self::SmoothMotion,
        Self::Connections,
        Self::Diagnostics,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Timeline => "Timeline",
            Self::Playback => "Playback",
            Self::RenderCache => "Render cache",
            Self::Proxies => "Proxies",
            Self::Tracking => "Tracking",
            Self::ObjectMasks => "Object masks",
            Self::Noise => "Noise removal",
            Self::Detail => "Detail",
            Self::SmoothMotion => "Smooth motion",
            Self::Storage => "Storage",
            Self::Connections => "Connections",
            Self::Diagnostics => "Diagnostics",
        }
    }
}
