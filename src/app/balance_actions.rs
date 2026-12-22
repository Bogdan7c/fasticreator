//! Баланс звука глазами окна: начать, дождаться, применить одной правкой и сказать, что вышло.
use super::EditorApp;
use super::sound_balance::{Balanced, Montage};
use crate::model::project::SequenceId;
use crate::model::sound_care::LoudnessTarget;
use crate::ui::notices;

impl EditorApp {
    pub(super) fn balance_sound(&mut self, target: LoudnessTarget) {
        let document = self.controller.document();
        // Пока считали, могли войти в составной клип: общий выход ему не принадлежит.
        if document.open_sequence() != SequenceId::Root {
            self.balancer.stop();
            return;
        }
        let montage = Montage {
            document,
            revision: self.controller.revision(),
            hearing: self.sound.hearing(),
            offline: self.save.unresolved_sources().iter().copied().collect(),
        };
        self.balancer.start(target, montage);
    }

    /// Забирает готовый баланс. Посреди жеста документ не трогает: рука ещё тянет ползунок.
    pub(super) fn follow_sound_balance(&mut self, context: &egui::Context) {
        if !self.controller.gesture_active() {
            if let Some(target) = self.balancer.outdated(self.controller.revision()) {
                self.balance_sound(target);
            }
            match self.balancer.poll() {
                Some(Ok(balanced)) => self.apply_balance(&balanced),
                Some(Err(reason)) => self.state.notify(notices::unbalanced_text(&reason)),
                None => {}
            }
        }
        self.state.balance_progress = self.balancer.progress();
        if self.state.balance_progress.is_some() {
            context.request_repaint_after(self.config.background.poll_interval);
        }
    }

    fn apply_balance(&mut self, balanced: &Balanced) {
        if let Some(command) = balanced.command() {
            match self.controller.apply(command) {
                Ok(outcome) => self.follow_change(outcome.change()),
                Err(error) => {
                    self.state.notify(notices::command_error_text(&error));
                    return;
                }
            }
        }
        self.state
            .notify(notices::balanced_text(balanced.loudness()));
    }
}
