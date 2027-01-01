//! Экран проверок. Окна у них нет, а показывать кадры кому-то надо: он отвечает за систему показа теми же шагами, что и `shell::native`.
use super::super::{EditorApp, SightWatch};
use egui::Context;
use gpu::FrameFate;

pub(in crate::app) struct StandScreen {
    watch: SightWatch<()>,
    /// Что становится с каждым кадром. Иначе как «закончен» — окно рисует, а человек этого не видит.
    pub(in crate::app) fate: FrameFate,
    /// Говорит ли драйвер, что стало с кадром.
    pub(in crate::app) confirms: bool,
}

impl Default for StandScreen {
    fn default() -> Self {
        Self {
            watch: SightWatch::default(),
            fate: FrameFate::Completed,
            confirms: true,
        }
    }
}

impl EditorApp {
    pub(in crate::app) fn stand_gives_a_frame(&mut self) {
        let fate = self.stand_screen.fate;
        if let Some(sign) = self.stand_screen.watch.next_frame(|()| fate) {
            self.sign_is_seen(sign);
        }
    }

    pub(in crate::app) fn stand_takes_the_frame(&mut self, context: &Context) {
        let sign = self.unseen_sign(context);
        self.stand_screen.watch.accepted((), sign);
    }
}
