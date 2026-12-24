//! Когда проигрыватель берёт готовые кадры, а когда рисует из исходных файлов.
use crate::stacks::StackShelf;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum ReadyFrames {
    /// Всё рисуется из исходных файлов.
    #[default]
    Ignored,
    /// Где готовое есть, показывается оно.
    Shown(StackShelf),
    /// Готовое помогает только проигрыванию: кадр на паузе всегда рисуется из исходных файлов и
    /// точен до последнего знака.
    WhilePlaying(StackShelf),
}

/// Для чего рисуют кадр.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FramePurpose {
    Playing,
    Still,
}

impl ReadyFrames {
    pub(super) fn shelf_for(&self, purpose: FramePurpose) -> Option<&StackShelf> {
        match self {
            Self::Ignored => None,
            Self::Shown(shelf) => Some(shelf),
            Self::WhilePlaying(shelf) => (purpose == FramePurpose::Playing).then_some(shelf),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_still_frame_of_a_check_never_comes_from_disk() {
        let shelf = StackShelf::open("/nonexistent".into());
        let uses = |frames: &ReadyFrames| {
            [FramePurpose::Playing, FramePurpose::Still]
                .map(|purpose| frames.shelf_for(purpose).is_some())
        };
        assert_eq!(uses(&ReadyFrames::Ignored), [false, false]);
        assert_eq!(uses(&ReadyFrames::Shown(shelf.clone())), [true, true]);
        assert_eq!(uses(&ReadyFrames::WhilePlaying(shelf)), [true, false]);
    }
}
