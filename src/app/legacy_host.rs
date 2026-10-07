//! Временный eframe host до переноса native shell в S19–S20.
//!
//! Host передаёт egui input и исполняет весь `FullOutput`: platform output
//! (clipboard, cursor, IME), viewport commands (включая CancelClose/Close),
//! repaint deadlines, texture deltas и shapes. `compose` лишь формирует эти
//! эффекты: решение о сохранении принадлежит SaveFlow, исполнение — host.
//! Headless caller наблюдает тот же output без создания окна или eframe Frame.

use super::EditorApp;

impl eframe::App for EditorApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.compose(ui);
    }
}
