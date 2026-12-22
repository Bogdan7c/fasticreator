//! Файлы, которые выбирает человек: материал, замена потерянного источника, таблица цвета
//! и место для готового видео. Диалог отвечает не сразу, поэтому просьба и ответ разделены.
use super::file_dialogs::FilePurpose;
use super::{EditorApp, split_media_paths};
use crate::editor::EditorCommand;
use crate::model::ids::MediaId;
use crate::ui::{confirm, notices};
use std::path::{Path, PathBuf};

impl EditorApp {
    pub(super) fn ask_for_file(&mut self, purpose: FilePurpose) {
        self.save.ask_for_file(purpose);
        self.follow_picked_files();
    }

    /// Разбирает готовый ответ диалога. Закрытый диалог ничего не меняет.
    pub(super) fn follow_picked_files(&mut self) {
        let Some(answer) = self.save.take_picked() else {
            return;
        };
        let Some(first) = answer.files.first() else {
            return;
        };
        match answer.purpose {
            FilePurpose::ImportMedia => self.import_files(&answer.files),
            FilePurpose::RelinkMedia(media) => self.relink_media(media, first),
            FilePurpose::Lut(clips) => self.add_lut(&clips, first.clone()),
            FilePurpose::ExportVideo { .. } => self.export_ui.set_output(first),
            // Файлы проекта разбирает сам поток записи.
            FilePurpose::OpenProject | FilePurpose::SaveProject { .. } => {}
        }
    }

    /// Ставит файлы в очередь импорта. Диалог и перетаскивание приходят сюда одним путём.
    /// Объяснение непригодных путей идёт последним: иначе его затёрла бы заметка об очереди.
    pub(super) fn import_files(&mut self, files: &[PathBuf]) {
        let paths = files
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let (paths, rejected) = split_media_paths(paths);
        if !paths.is_empty() {
            self.enqueue_imports(&paths);
        }
        self.report_rejected_paths(rejected);
    }

    fn relink_media(&mut self, media: MediaId, file: &Path) {
        let path = file.to_string_lossy().into_owned();
        match self
            .controller
            .apply(EditorCommand::RelinkMediaSource { media, path })
        {
            Ok(outcome) => {
                // Файл только что выбрали в диалоге: он на месте, пометку о потере снимаем.
                self.save.mark_source_relinked(media);
                self.follow_change(outcome.change());
            }
            Err(error) => self.state.notify(notices::command_error_text(&error)),
        }
    }

    /// Пока открыт системный диалог, окно затемнено: правки под ним не начать, но картинка
    /// и звук идут дальше. Кнопка спасает от диалога, который завис или потерялся.
    pub(super) fn show_dialog_wait(&mut self, ui: &mut egui::Ui) {
        if !self.save.dialog_open() {
            return;
        }
        if confirm::show_file_dialog_wait(ui, &self.config) {
            self.save.give_up_on_dialog();
        }
        ui.ctx()
            .request_repaint_after(self.config.background.poll_interval);
    }
}
