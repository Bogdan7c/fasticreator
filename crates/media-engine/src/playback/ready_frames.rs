//! Откуда проигрыватель берёт кадры: готовые с диска, по лёгким копиям или из исходных файлов.
use crate::{proxies::ProxyShelf, render::Detail, snaps::SnapOrder, stacks::StackShelf};
use std::{sync::Arc, time::Duration};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PictureSources {
    pub frames: ReadyFrames,
    /// Лёгкие копии тяжёлых файлов. `None` — клипы читают оригиналы.
    pub proxies: Option<ProxyShelf>,
    pub stills: Stills,
    /// Что снимать в каждом кадре и в звуке для чёрного ящика. `None` — ничего, и ничего не занято.
    pub snaps: Option<Arc<SnapOrder>>,
}

/// Каким остаётся кадр на паузе, если его показали облегчённым.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stills {
    #[default]
    AsPlayed,
    /// Рисуется заново по оригиналам, если провисел столько. Пока плейхед тащат рукой, видеокарта
    /// занята только лёгкой работой.
    ExactAfter(Duration),
}

impl PictureSources {
    pub(super) fn detail_for(&self, purpose: FramePurpose) -> Detail {
        match purpose {
            FramePurpose::Playing | FramePurpose::Still => Detail::Fast(self.proxies.clone()),
            FramePurpose::ExactStill => Detail::Exact,
        }
    }
}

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
pub(crate) enum FramePurpose {
    Playing,
    Still,
    /// Кадр уже показали в облегчённом виде, и глаза остановились на нём.
    ExactStill,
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
