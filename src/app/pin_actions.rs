//! Булавки и клавиатура, их инструмент и просьбы инспектора.
use super::EditorApp;
use crate::{
    editor::{EditorAction, EditorCommand, PinEdit},
    model::ids::ClipId,
    ui::inspector::PinRequest,
};
use egui::{Key, Modifiers};

const OUT_OF_SIGHT: &str = "Move the playhead over the clip to pin its picture.";

impl EditorApp {
    pub(super) fn follow_pin_request(&mut self, request: PinRequest) {
        match request {
            PinRequest::Open(clip) => self.open_pins(clip),
            PinRequest::Choose { clip, pin } => {
                self.open_pins(clip);
                self.state.pin_tool.choose(pin);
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

    /// Клавиши открытого инструмента. Вызывается раньше сочетаний редактора: Delete вынимает булавку, а не
    /// удаляет клип.
    pub(super) fn follow_pin_keys(&mut self, ui: &egui::Ui) {
        let Some(clip) = self.state.pin_tool.clip() else {
            return;
        };
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) {
            self.state.pin_tool.close();
            return;
        }
        // Булавку показала программа — Delete о прежней цели человека, и разберут его дальше.
        let pin = self.state.pin_tool.chosen();
        let Some(pin) = pin.filter(|_| self.state.held_delete().is_none()) else {
            return;
        };
        if (pressed(Key::Backspace) || pressed(Key::Delete)) && self.state.pin_tool.grip().is_none()
        {
            self.state.pin_tool.choose(None);
            let edit = PinEdit::Remove(pin);
            let command = EditorCommand::EditPins { clip, edit };
            self.apply_actions(vec![EditorAction::Command(command)]);
        }
    }
}
