//! Действия панели превью: каждое уходит своему владельцу — плееру, документу или истории.
use super::EditorApp;
use crate::editor::{EditorAction, EditorCommand};
use crate::state::player::TransportAction;
use crate::ui::preview::PreviewAction;

// Интеграция preview pipeline с владельцем приложения.
impl EditorApp {
    /// Выбор «выделять щелчком по картинке» действует сразу и переживает перезапуск.
    pub(super) fn toggle_picture_picking(&mut self) {
        self.workspace.toggle_picture_picking();
        self.state.canvas.picks_clips = self.workspace.settings().picture_picking;
    }

    // Применяем действия preview по владельцам: транспорт, document settings и adapter sync.
    pub(super) fn apply_preview_actions(
        &mut self,
        actions: Vec<PreviewAction>,
        context: &egui::Context,
    ) {
        // Сохраняем порядок кликов, введённого timecode и меню в одном UI-кадре.
        for action in actions {
            // Разбираем намерение по области ответственности.
            match action {
                PreviewAction::ToggleHoverPreviews => {
                    self.workspace.toggle_hover_previews();
                    self.state.library.hover_previews = self.workspace.settings().hover_previews;
                }
                PreviewAction::TogglePicturePicking => self.toggle_picture_picking(),
                PreviewAction::WearFormat(format) => self.wear_format(format),
                PreviewAction::WearLook(look) => self.wear_look(Some(look)),
                PreviewAction::CheckOriginals => self.toggle_originals(),
                PreviewAction::SetScopes(scopes) => {
                    self.set_scopes(scopes, context);
                }
                // Транспорт меняет один PlayerState и при необходимости уведомляет provider.
                PreviewAction::Transport(action) => self.apply_transport_action(action),
                PreviewAction::RecordVoice => self.toggle_voice_recording(),
                // Canvas возвращает обычные команды и границы жеста: история остаётся владельцем controller.
                PreviewAction::Editor(action) => self.apply_actions(vec![action]),
                // Качество является настройкой документа и поэтому идёт через history command.
                PreviewAction::SetPreviewQuality(quality) => {
                    // Берём прежние настройки без заимствования controller на время команды.
                    let settings = self
                        .controller
                        .document()
                        .project_settings()
                        .with_preview_quality(quality);
                    // Применяем обычной командой, чтобы Undo вернул предыдущее качество.
                    self.apply_actions(vec![EditorAction::Command(
                        EditorCommand::SetProjectSettings { settings },
                    )]);
                    // Новая ревизия и качество требуют нового снимка.
                    self.sync_preview();
                }
                // Пропорция кадра — тоже сохранённая геометрия проекта.
                PreviewAction::SetFrameAspect(preset) => {
                    // Меняем только размер, сохраняя частоту, звук и качество.
                    let settings = self
                        .controller
                        .document()
                        .project_settings()
                        .with_frame_size(preset.frame_size());
                    // Команда становится отдельной исторической правкой документа.
                    self.apply_actions(vec![EditorAction::Command(
                        EditorCommand::SetProjectSettings { settings },
                    )]);
                    // Новой геометрии соответствует новый кадр preview.
                    self.sync_preview();
                }
            }
        }
    }

    pub(super) fn apply_transport_action(&mut self, action: TransportAction) {
        if self.voice_takes_over(action) {
            return;
        }
        self.route_playback_transport(action);
    }

    pub(super) fn sync_preview(&mut self) {
        // Continuous playback — единственный active producer поверхности.
        self.sync_playback_plan();
    }
}
