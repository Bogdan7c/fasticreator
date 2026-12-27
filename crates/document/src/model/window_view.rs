//! Вид окна, который проект помнит между запусками.
//!
//! Это не часть документа: версии он не меняет, в отмену не попадает и сохранять проект не заставляет. Файл хранит его
//! рядом с документом, чтобы проект открылся таким, каким его оставили.
use super::settings::FrameSize;

/// Что о взгляде на проект помнит его файл.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WindowView {
    pub preview_quality: PreviewQuality,
}

impl WindowView {
    /// Каким проект открывается, если его никто ещё не настраивал.
    pub const USUAL: Self = Self {
        preview_quality: PreviewQuality::Full,
    };
}

/// В каком размере плеер рисует кадр, пока монтируют. Экспорт о нём не знает.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PreviewQuality {
    /// Вдвое меньше по каждой стороне: видеокарте вчетверо меньше работы.
    Draft,
    /// В размере кадра проекта.
    #[default]
    Full,
}

impl PreviewQuality {
    /// По порядку меню.
    pub const ALL: [Self; 2] = [Self::Draft, Self::Full];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Draft",
            Self::Full => "Full",
        }
    }

    /// Размер кадра плеера для проекта в кадре `project`.
    pub const fn frame_size(self, project: FrameSize) -> FrameSize {
        match self {
            Self::Draft => project.halved(),
            Self::Full => project,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_draft_is_half_as_large_on_each_side() {
        let frame = FrameSize::new(1920, 1081).unwrap();
        assert_eq!(PreviewQuality::default().frame_size(frame), frame);
        // Нечётная сторона округляется вверх: пустого кадра не бывает.
        let draft = PreviewQuality::Draft.frame_size(frame);
        assert_eq!(draft, FrameSize::new(960, 541).unwrap());
    }
}
