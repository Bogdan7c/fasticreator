//! Клавиши рисования фигур: Enter кончает путь пера, Backspace убирает его точку, Escape кладёт
//! инструмент.
use super::EditorApp;
use crate::editor::{EditorAction, EditorCommand};
use egui::{Key, Modifiers};

impl EditorApp {
    /// Вызывается раньше сочетаний редактора: Backspace во время рисования убирает точку, а не клип.
    pub(super) fn follow_draw_keys(&mut self, ui: &egui::Ui) {
        if self.state.draw_tool.kind().is_none() {
            return;
        }
        // Пока выделена графика, новая фигура ложится внутрь неё.
        if self.state.draw_tool.start().is_none() {
            self.enter_selected_graphic();
        }
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let has_points = self.state.draw_tool.pen().is_some();
        if has_points && (pressed(Key::Backspace) || pressed(Key::Delete)) {
            self.state.draw_tool.undo_point();
        }
        // Поставленные точки Escape не выбрасывает: линия из них уже видна.
        let is_done = has_points && pressed(Key::Enter);
        if is_done || pressed(Key::Escape) {
            self.finish_pen();
            self.state.draw_tool.put_away();
        }
    }

    /// Незамкнутый путь из того, что уже поставлено. Из одной точки не выйдет ничего.
    fn finish_pen(&mut self) {
        let frame = self.controller.document().settings().frame_size();
        let pen = self.state.draw_tool.pen();
        let path = pen.and_then(|pen| pen.finished(/* is_closed */ false, frame));
        if let Some(spec) = path {
            let spec = self.controller.document().fitted_inside(spec);
            let command = EditorCommand::ConnectClip { spec };
            self.apply_actions(vec![EditorAction::Command(command)]);
        }
    }
}
