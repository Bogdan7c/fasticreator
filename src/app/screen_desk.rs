//! Рассказывает чужим программам, что на экране и что слышно: кладёт снимок на стол порта [`ScreenDesk`].
//!
//! Кладут его дважды за кадр окна: когда панели закончили и когда система показа окно приняла. За закрытой дверью слушать некому, и
//! снимка нет.
use super::EditorApp;
use crate::{
    session::screen::{
        Notice, ScreenDesk, ScreenStatus, ScreenTold, ShownLevels, Shows, WindowAwaits,
    },
    state::{levels::PlaybackLevels, player::PreviewStatus},
};
use protocol::Revision;
use std::{sync::Arc, time::Instant};

#[derive(Default)]
pub(super) struct ScreenTeller(Arc<ScreenDesk>);

impl ScreenTeller {
    pub(super) const fn desk(&self) -> &Arc<ScreenDesk> {
        &self.0
    }
}

impl EditorApp {
    /// Кладёт снимок, если его есть кому читать.
    pub(super) fn tell_screen(&mut self) {
        let Some(place) = self.window_teller.place() else {
            return;
        };
        let player = &self.state.player;
        let shows = match () {
            () if self.playback.trial().is_some() => Shows::WithoutGaps,
            () if self.controller.gesture_active() || self.preview.is_some() => Shows::Attempt,
            () => Shows::Document,
        };
        let revision = Revision(self.controller.revision().value());
        let trail = self.playback.trail();
        let voices = self.noisy_voices();
        let clean_voice = voices.is_awaited.then_some(WindowAwaits::CleanVoice);
        let awaits = self.playback.awaits().into_iter().chain(clean_voice);
        let told = ScreenTold {
            place: place.clone(),
            status: status_of(player.preview_status()),
            accepted: (revision, shows, player.playhead()),
            drawn: trail.drawn(),
            on_screen: trail.on_screen(),
            is_current: self.playback.is_screen_current(),
            awaits: awaits.collect(),
            failed_voices: voices.failed,
            never_comes: self.masks_left_undone(),
            canvas: self.playback.canvas(),
            is_playing: player.is_playing(),
            levels: levels_of(player.levels()),
            notice: self.state.last_notice.as_ref().map(|text| Notice {
                text: text.clone(),
                detail: self.state.notice_detail().map(str::to_owned),
            }),
        };
        self.screen_teller.desk().tell(told);
    }

    /// Система показа приняла это окно вместе с кадром, который в нём нарисован.
    pub(crate) fn window_reached_screen(&mut self) {
        if self.playback.reach_screen(Instant::now()) {
            self.tell_screen();
        }
    }
}

fn levels_of(shown: &PlaybackLevels) -> ShownLevels {
    ShownLevels {
        output: shown.output,
        reduction_db: shown.reduction_db,
        short_term: shown.short_term,
        integrated: shown.integrated,
        tracks: shown.tracks(),
    }
}

const fn status_of(status: PreviewStatus) -> ScreenStatus {
    match status {
        PreviewStatus::Buffering => ScreenStatus::Buffering,
        PreviewStatus::NoFrame => ScreenStatus::NoFrame,
        PreviewStatus::Loading => ScreenStatus::Loading,
        PreviewStatus::Seeking => ScreenStatus::Seeking,
        PreviewStatus::Ready => ScreenStatus::Ready,
        PreviewStatus::Stale => ScreenStatus::Stale,
        PreviewStatus::Failed => ScreenStatus::Failed,
        PreviewStatus::Offline => ScreenStatus::Offline,
    }
}
