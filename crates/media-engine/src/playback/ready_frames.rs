//! Откуда проигрыватель берёт кадры: готовые с диска, по лёгким копиям или из исходных файлов.
use crate::{proxies::ProxyShelf, render::Detail, snaps::SnapOrder, stacks::StackShelf};
use std::{sync::Arc, time::Duration};
use trace::FrameTrace;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PictureSources {
    pub frames: ReadyFrames,
    /// Лёгкие копии тяжёлых файлов. `None` — клипы читают оригиналы.
    pub proxies: Option<ProxyShelf>,
    pub stills: Stills,
    /// Что снимать в каждом кадре и в звуке для чёрного ящика. `None` — ничего, и ничего не занято.
    pub snaps: Option<Arc<SnapOrder>>,
}

/// Что станет с кадрами, если картинку брать из другого места.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourcesChange {
    /// Нарисованное больше не годится: и запас, и кадр на экране соберут заново.
    Redraws,
    /// Нарисованное остаётся, меняются только следующие кадры.
    KeepsFrames,
}

/// Идёт ли игра. Пока первый кадр или звук готовят, она уже идёт.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Plays,
    Stands,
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
    /// Чего стоит перейти отсюда на `next`.
    ///
    /// Заказ на снимки картинку не меняет, поэтому запас кадров из-за него не выбрасывают: чёрный ящик сам добавил бы заминку в то
    /// происшествие, которое снимает. На паузе следующих кадров не будет, и ради нового заказа рисуют стоящий, а ради снятого — ничего.
    pub fn change_to(&self, next: &Self, motion: Motion) -> SourcesChange {
        let same_picture = Self {
            snaps: self.snaps.clone(),
            ..next.clone()
        };
        let has_new_order = self.snaps != next.snaps
            && next.snaps.as_ref().is_some_and(|order| order.takes_still());
        if same_picture != *self || (motion == Motion::Stands && has_new_order) {
            SourcesChange::Redraws
        } else {
            SourcesChange::KeepsFrames
        }
    }

    pub(super) fn detail_for(&self, purpose: FramePurpose) -> Detail {
        match purpose {
            FramePurpose::Playing | FramePurpose::Still => Detail::Fast(self.proxies.clone()),
            FramePurpose::ExactStill => Detail::Exact,
        }
    }

    /// Что снять в этом кадре. Прореживают только кадры проигрывания: на паузе другого не будет.
    pub(super) fn snaps_for(
        &self,
        purpose: FramePurpose,
        frame: FrameTrace,
    ) -> Option<Arc<SnapOrder>> {
        let is_taken = |order: &Arc<SnapOrder>| match purpose {
            FramePurpose::Playing => order.takes(frame),
            FramePurpose::Still | FramePurpose::ExactStill => order.takes_still(),
        };
        self.snaps.clone().filter(is_taken)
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
