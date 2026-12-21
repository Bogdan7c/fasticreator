//! Подтверждённое закрытие: документ уже защищён SaveFlow, но окно нельзя разрушать,
//! пока потоки движка держат кадры видеокарты.
use super::EditorApp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CloseState {
    Open,
    /// Движок остановлен, настройки записаны, окну отправлена команда закрыться.
    Complete,
}

impl EditorApp {
    /// Разрешение читается до нового ввода: иначе успешная запись могла бы разрешить
    /// закрытие, а тот же кадр интерфейса успел бы внести несохранённую правку.
    pub(super) fn follow_close_approval(&mut self, context: &egui::Context) -> bool {
        if !self.save.take_close_approval() {
            return false;
        }
        self.frames.clear();
        // Дожидается потоков проигрывателя: дорисовать остаётся не больше одного кадра.
        self.playback.shutdown();
        self.workspace.flush();
        self.close = CloseState::Complete;
        context.send_viewport_cmd(egui::ViewportCommand::Close);
        true
    }
}
