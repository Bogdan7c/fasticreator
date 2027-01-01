//! Экран проверок. Окна у них нет, а показывать кадры кому-то надо: он отвечает за систему показа теми же шагами, что и `shell::native`.
use super::super::{EditorApp, SightWatch};
use gpu::FrameFate;

#[derive(Default)]
pub(in crate::app) struct StandScreen {
    watch: SightWatch<()>,
    /// Кадры окно рисует, а до экрана они не доходят.
    pub(in crate::app) is_dark: bool,
}

impl EditorApp {
    pub(in crate::app) fn stand_gives_a_frame(&mut self) {
        let fate = if self.stand_screen.is_dark {
            FrameFate::Queued
        } else {
            FrameFate::Completed
        };
        if let Some(sign) = self.stand_screen.watch.next_frame(|()| fate) {
            self.sign_is_seen(sign);
        }
    }

    pub(in crate::app) fn stand_takes_the_frame(&mut self) {
        let sign = self.unseen_sign();
        self.stand_screen.watch.accepted((), sign);
    }
}
