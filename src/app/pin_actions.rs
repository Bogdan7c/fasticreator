//! Булавки и клавиатура, их инструмент и просьбы инспектора.
use super::EditorApp;
use crate::{model::ids::ClipId, ui::inspector::PinRequest};
use egui::{Key, Modifiers};

const OUT_OF_SIGHT: &str = "Move the playhead over the clip to pin its picture.";

impl EditorApp {
    pub(super) fn follow_pin_request(&mut self, request: PinRequest) {
        match request {
            PinRequest::Open(clip) => self.open_pins(clip),
            PinRequest::Choose { clip, pin } => {
                self.open_pins(clip);
                self.state.choose_pin(clip, pin);
            }
        }
    }

    fn open_pins(&mut self, clip: ClipId) {
        // Прикалывать вслепую нельзя: место выбирают по картинке.
        if let Some(reason) = self.out_of_sight(clip, OUT_OF_SIGHT) {
            self.state.notify(reason);
            return;
        }
        // На кадре работает что-то одно.
        self.state.color_hand.put_away();
        self.state.track_tool.close();
        self.state.mask_tool.close();
        self.state.pin_tool.open(clip);
    }

    /// Escape закрывает инструмент. Вызывается раньше сочетаний редактора.
    pub(super) fn follow_pin_keys(&mut self, ui: &egui::Ui) {
        let is_open = self.state.pin_tool.clip().is_some();
        if is_open && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            self.state.leave_pins();
        }
    }
}
