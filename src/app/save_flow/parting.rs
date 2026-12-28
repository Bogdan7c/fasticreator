//! Расставание с проектом: закрыть окно, открыть другой, начать новый. Спрашивают, только когда без ответа работа
//! пропала бы. Если проект и так сохраняется сам, вопрос был бы лишним.
use super::{Purpose, SaveFlow, WindowController};
use crate::{
    editor::SaveState,
    saving::{PendingIntent, SaveEvent},
};
use std::path::PathBuf;

/// Просьба, которая ждёт конца записи.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Waiting {
    pub intent: PendingIntent,
    pub leftover: Leftover,
}

/// Что делать с правками, которые не попали в эту запись.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Leftover {
    /// Записать и их: человек выбрал «Save» или включил автосохранение.
    Write,
    /// Спросить: согласия на запись никто не давал.
    Ask,
}

/// Чем хотели заменить проект.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Replacement {
    New,
    File(PathBuf),
}

impl Waiting {
    pub(super) const fn writing(intent: PendingIntent) -> Self {
        Self {
            intent,
            leftover: Leftover::Write,
        }
    }

    pub(super) const fn asking(intent: PendingIntent) -> Self {
        Self {
            intent,
            leftover: Leftover::Ask,
        }
    }
}

impl SaveFlow {
    /// Расстаётся с проектом, а несохранённое сначала бережёт.
    pub(super) fn request(
        &mut self,
        intent: PendingIntent,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        // Чужая правка могла выйти после прошлого взгляда окна: решать по нему — значит потерять её молча.
        controller.look();
        let state = controller.save_state();
        if !needs_warning(state) {
            self.finish_with_project(intent, controller, events);
        } else if self.keeps_itself() {
            let is_kept = controller.save_in_progress()
                || self.start_write(controller, events, Purpose::Autosave);
            if is_kept {
                self.after_write = Some(Waiting::writing(intent));
            } else {
                self.question = Some(intent);
            }
        } else if state == SaveState::Saving {
            // Человек только что сохранил сам. Спрашивать рано: возможно, терять уже нечего.
            self.after_write = Some(Waiting::asking(intent));
        } else {
            self.question = Some(intent);
        }
    }

    /// Пока вопрос висел, проект записали: автосохранение или чужая программа. Спрашивать больше не о чем.
    pub(super) fn drop_settled_question(
        &mut self,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        if needs_warning(controller.save_state()) {
            return;
        }
        if let Some(intent) = self.question.take() {
            self.request(intent, controller, events);
        }
    }

    /// Записывает ли проект себя сам: включено автосохранение и есть куда писать.
    fn keeps_itself(&self) -> bool {
        self.autosave.wanted.is_on && self.has_file()
    }

    /// Проект не сменился: в нём появилась работа, о которой человек не знал. Её берегут, как любую другую, а выбранный
    /// файл помнят: искать его в диалоге второй раз незачем.
    pub fn try_again(
        &mut self,
        refused: Replacement,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        match refused {
            Replacement::New => self.request_new(controller, events),
            Replacement::File(path) => self.request_open_file(path, controller, events),
        }
    }
}

/// Предупреждают о правках, идущей и неудачной записи: во всех трёх случаях файл не содержит то, что видит человек.
const fn needs_warning(state: SaveState) -> bool {
    matches!(
        state,
        SaveState::Dirty | SaveState::Saving | SaveState::SaveFailed
    )
}
