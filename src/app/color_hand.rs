//! Рука на кадре: когда её берут и убирают. Инструмент рисования фигур убирает тот же Escape.
use super::EditorApp;
use crate::ui::inspector::HandRequest;
use egui::{Key, Modifiers};

impl EditorApp {
    pub(super) fn follow_hand_request(&mut self, request: HandRequest) {
        match request {
            HandRequest::TakeOut => {
                // На кадре работает что-то одно.
                self.state.mask_tool.close();
                self.state.track_tool.close();
                self.finish_open_crop();
                self.state.color_hand.take_out();
            }
            HandRequest::PutAway => self.state.color_hand.put_away(),
        }
    }

    /// Escape убирает руку и инструмент рисования. Начатую протяжку он отменяет раньше, вместе с её жестом.
    pub(super) fn follow_hand_keys(&mut self, ui: &egui::Ui) {
        let escape = || ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if self.state.color_hand.is_out() && escape() {
            self.state.color_hand.put_away();
        }
        if self.state.draw_tool.kind().is_some() && escape() {
            self.state.draw_tool.put_away();
        }
    }
}

#[cfg(test)]
#[path = "color_hand_tests.rs"]
mod tests;
