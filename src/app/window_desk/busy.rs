//! Чем человек занят прямо сейчас. Чужая просьба этого не прерывает: она получает отказ, и её можно повторить.
use super::super::{EditorApp, close::CloseState};
use egui::Context;
use protocol::window::WindowBusy;

impl EditorApp {
    /// `None` — ничем, что можно оборвать. Открытые настройки не в счёт: в них смотрят, что программа делает.
    pub(in crate::app) fn busy_with(&self, context: &Context) -> Option<WindowBusy> {
        if self.voice.is_some() {
            return Some(WindowBusy::VoiceRecording);
        }
        if self.is_person_asked() {
            return Some(WindowBusy::Question);
        }
        // Обрезка сама держит жест, а запись движения его ждёт: сперва узнают их.
        if self.state.canvas.crop_subject().is_some() {
            return Some(WindowBusy::Crop);
        }
        if self.state.recording.armed().is_some() {
            return Some(WindowBusy::MotionRecording);
        }
        let is_typing = context.egui_wants_keyboard_input()
            || self.state.title_tool.writing().is_some()
            || self.state.tables.pen.is_some();
        if is_typing {
            return Some(WindowBusy::Typing);
        }
        self.is_hand_at_work(context).then_some(WindowBusy::Gesture)
    }

    /// Окно ждёт ответа, или открыта форма, которую заполняют.
    fn is_person_asked(&self) -> bool {
        self.save.question().is_some()
            || self.save.asks_now()
            || self.save.dialog_open()
            || self.close != CloseState::Open
            || self.export_ui.is_open()
            || self.project_settings.is_open()
            || self.state.variants.is_asking()
            || self.homeless.is_some()
            || self.left_over.is_asked()
    }

    /// Рука что-то ведёт, или на кадре начато то, что ещё не закончено: контур, перо, рамка вокруг предмета.
    fn is_hand_at_work(&self, context: &Context) -> bool {
        self.controller.gesture_active()
            || context.input(|input| input.pointer.any_down())
            || self.state.mask_tool.draft().is_some()
            || self.state.draw_tool.pen().is_some()
            || self.state.track_tool.corner().is_some()
            || self.state.timeline.is_interacting()
    }
}
