//! Вид окна в файле: отдельная часть рядом с документом.
use super::schema::is_default;
use crate::model::window_view::{PreviewQuality, WindowView};
use serde::{Deserialize, Serialize};

/// Обычное не записывается.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewFile {
    #[serde(default, skip_serializing_if = "is_default")]
    pub preview_quality: PreviewQualityFile,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PreviewQualityFile {
    Draft,
    #[default]
    Full,
}

impl From<WindowView> for ViewFile {
    fn from(view: WindowView) -> Self {
        Self {
            preview_quality: match view.preview_quality {
                PreviewQuality::Draft => PreviewQualityFile::Draft,
                PreviewQuality::Full => PreviewQualityFile::Full,
            },
        }
    }
}

impl From<ViewFile> for WindowView {
    fn from(file: ViewFile) -> Self {
        Self {
            preview_quality: match file.preview_quality {
                PreviewQualityFile::Draft => PreviewQuality::Draft,
                PreviewQualityFile::Full => PreviewQuality::Full,
            },
        }
    }
}
