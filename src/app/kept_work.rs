//! Вопросы о работе, которой не место в своём файле: его изменила другая программа, он открыт ещё где-то, или после прошлого
//! запуска осталась копия.
use super::{EditorApp, save_flow::Urgency};
use crate::{
    ending::Aside,
    project_file::FileTrouble,
    saving::FileChoice,
    ui::confirm::{self, CopyAnswer},
};

impl EditorApp {
    /// Отложенный вопрос ждёт, пока человек отпустит мышь и допечатает: он ни о чём не просил, а клавиши достались бы кнопкам.
    fn file_question(&self, context: &egui::Context) -> Option<FileTrouble> {
        let (trouble, urgency) = self.save.stuck()?;
        let hands_are_busy =
            || self.controller.gesture_active() || context.egui_wants_keyboard_input();
        let waits = urgency == Urgency::WhenHandsAreFree && hands_are_busy();
        // Одного вопроса зараз хватает.
        let is_covered = self.save.question().is_some() || self.save.dialog_open();
        (!waits && !is_covered).then_some(trouble)
    }

    pub(super) fn show_file_question(&mut self, ui: &mut egui::Ui) {
        let Some(trouble) = self.file_question(ui.ctx()) else {
            return;
        };
        self.save.is_asked();
        let answer = match trouble {
            FileTrouble::ChangedOutside => confirm::show_changed_outside(ui, &self.config),
            FileTrouble::OpenElsewhere => confirm::show_open_elsewhere(ui, &self.config),
        };
        if let Some(choice) = answer {
            self.answer_file_question(choice);
        }
    }

    pub(super) fn answer_file_question(&mut self, choice: FileChoice) {
        let name = self.state.project_name.clone();
        let (controller, events) = (&mut self.controller, &mut self.save_events);
        self.save.answer_stuck(choice, &name, controller, events);
        // Проект мог смениться: последствия видны в этом же кадре.
        self.flush_save_events();
    }

    /// Копии, о которых человеку ещё не говорили. Смотрят один раз, при запуске: то, что бережёт соседнее окно, ещё не наше.
    pub(super) fn look_for_copies(&mut self, aside: &Aside) {
        self.kept_copies = aside.untold();
    }

    pub(super) fn show_copy_question(&mut self, ui: &mut egui::Ui) {
        if self.kept_copies.is_empty() || self.modal_blocks_editor_input() {
            return;
        }
        if let Some(answer) = confirm::show_kept_copy(ui, &self.config, &self.kept_copies) {
            self.answer_copy_question(answer);
        }
    }

    pub(super) fn answer_copy_question(&mut self, answer: CopyAnswer) {
        let copies = std::mem::take(&mut self.kept_copies);
        let Some(newest) = copies.first() else {
            return;
        };
        match answer {
            CopyAnswer::Open => {
                // Об остальных спросят в следующий раз: открыть можно только одну.
                Aside::told(newest);
                let (controller, events) = (&mut self.controller, &mut self.save_events);
                self.save
                    .request_open_file(newest.clone(), controller, events);
                self.flush_save_events();
            }
            CopyAnswer::ShowInFolder => {
                let folder = newest.parent().unwrap_or(newest);
                if let Err(error) = (self.folder_opener)(folder) {
                    eprintln!("Папка с копиями не открылась: {error}");
                    self.state.notify(folder.display().to_string());
                }
                copies.iter().for_each(|copy| Aside::told(copy));
            }
            CopyAnswer::Later => {}
        }
    }
}
