//! Подтверждённое закрытие: документ уже защищён SaveFlow, но native window
//! нельзя разрушать, пока playback не вернул ресурсы исходным владельцам.
use super::{EditorApp, playback_bridge::ShutdownProgress};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CloseState {
    Open,
    Draining,
    Complete,
}

impl EditorApp {
    /// Approval читается до нового input: иначе успешная запись могла бы разрешить
    /// закрытие, а тот же UI кадр успел бы внести несохранённую правку.
    pub(super) fn follow_close_approval(&mut self, context: &egui::Context) -> bool {
        if !self.save.take_close_approval() {
            return false;
        }
        self.close = CloseState::Draining;
        self.frames.clear();
        self.progress_confirmed_close(context);
        true
    }

    pub(super) fn progress_confirmed_close(&mut self, context: &egui::Context) {
        match self.close {
            CloseState::Open | CloseState::Complete => return,
            CloseState::Draining => {}
        }
        let progress = self.playback.poll_confirmed_shutdown();
        match progress {
            ShutdownProgress::Draining => {
                context.request_repaint_after(self.config.background.poll_interval);
            }
            ShutdownProgress::Complete => {
                self.workspace.flush();
                self.close = CloseState::Complete;
                context.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}
