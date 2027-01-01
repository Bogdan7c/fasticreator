//! Чем человек занят прямо сейчас. Чужая просьба этого не прерывает: она получает отказ, и её можно повторить.
use super::super::{EditorApp, close::CloseState};
use crate::widgets::chrome::is_searching;
use egui::Context;
use protocol::window::WindowBusy;

impl EditorApp {
    /// `None` — ничем, что можно оборвать. Открытые настройки не в счёт: в них смотрят, что программа делает.
    pub(in crate::app) fn busy_with(&self, context: &Context) -> Option<WindowBusy> {
        let is_in_field = context.text_edit_focused();
        let is_pressing = context.input(|input| input.pointer.any_down());
        let is_on_trial = self.playback.trial().is_some();
        self.unfinished()
            .or(is_in_field.then_some(WindowBusy::Typing))
            .or(is_pressing.then_some(WindowBusy::Gesture))
            .or(is_on_trial.then_some(WindowBusy::Trial))
    }

    /// Что человеку закончить, прежде чем нажимать Show. В счёт идёт только то, что щелчок принял бы или бросил: прижатая кнопка мыши —
    /// это нажатие на сам Show, пробу без пауз человек вправе оборвать, а в поиске набранное остаётся.
    pub(in crate::app) fn show_waits_for(&self, context: &Context) -> Option<&'static str> {
        let would_lose_text = context.text_edit_focused() && !is_searching(context);
        let typing = would_lose_text.then_some(WindowBusy::Typing);
        Some(match self.unfinished().or(typing)? {
            WindowBusy::VoiceRecording => "Finish the voice recording first",
            WindowBusy::Question => "Answer the open question first",
            WindowBusy::Crop => "Finish the crop first",
            WindowBusy::MotionRecording => "Finish the motion recording first",
            WindowBusy::Typing => "Finish typing first",
            WindowBusy::Gesture => "Finish the current change first",
            WindowBusy::Trial => return None,
        })
    }

    /// Начатое, которое чужой или свой переход принял бы или бросил. О курсоре в поле ввода спрашивают отдельно.
    fn unfinished(&self) -> Option<WindowBusy> {
        if self.voice.is_some() || self.asked_voice.is_some() {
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
        if self.state.title_tool.writing().is_some() || self.state.tables.pen.is_some() {
            return Some(WindowBusy::Typing);
        }
        self.is_hand_at_work().then_some(WindowBusy::Gesture)
    }

    /// Окно ждёт ответа, или открыта форма, которую заполняют.
    fn is_person_asked(&self) -> bool {
        self.save.holds_the_window()
            || self.close != CloseState::Open
            || self.export_ui.is_open()
            || self.project_settings.is_open()
            || self.state.variants.is_asking()
            || self.homeless.is_some()
            || self.left_over.is_asked()
            || self.unfinished_voices.is_asked()
    }

    /// Рука что-то ведёт, или на кадре начато то, что ещё не закончено: контур, перо, рамка вокруг предмета.
    fn is_hand_at_work(&self) -> bool {
        self.controller.gesture_active()
            || self.state.mask_tool.draft().is_some()
            || self.state.draw_tool.pen().is_some()
            || self.state.track_tool.corner().is_some()
            || self.state.timeline.is_interacting()
    }
}
