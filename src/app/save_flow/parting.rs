//! Расставание с проектом: закрыть окно, открыть другой, начать новый. Спрашивают, только когда без ответа работа
//! пропала бы. Если проект и так сохраняется сам, вопрос был бы лишним.
use super::{Purpose, Question, SaveFlow, WindowController};
use crate::{
    editor::SaveState,
    saving::{PendingIntent, SaveEvent},
    session::project::has_nothing_to_lose,
};
use kernel::NoEdits;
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
    /// Пока человек расстаётся с проектом, чужие программы его не правят: каждая их правка требовала бы ещё одной записи, и до конца дело
    /// могло бы не дойти. Остался вопрос или выбор файла — их принимают снова: ответа можно ждать часами. Кроме второго вопроса
    /// подряд: сохранять человек уже отказался, а чужие правки возвращали бы этот вопрос без конца.
    ///
    /// Зовут, когда события файла применены: замена проекта, которая их ждала, уже случилась.
    pub fn follow_clients(&self, controller: &WindowController) {
        let waits_for_write = self.after_write.is_some() && !self.dialogs.is_open();
        let is_asked_again = self.question.is_some() && self.has_refused_to_save;
        let host = controller.host();
        if waits_for_write || is_asked_again || self.close_approved {
            host.refuse_edits(NoEdits::Parting);
        } else {
            host.accept_edits(NoEdits::Parting);
        }
    }

    /// Расстаётся с проектом, а несохранённое сначала бережёт.
    pub(super) fn request(
        &mut self,
        intent: PendingIntent,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        controller.host().refuse_edits(NoEdits::Parting);
        // Чужая правка могла выйти после прошлого взгляда окна: решать по нему — значит потерять её молча.
        controller.look();
        let state = controller.save_state();
        if !needs_warning(state) {
            self.finish_with_project(intent, controller, events);
        } else if state == SaveState::Saving {
            // Спрашивать рано: возможно, терять уже нечего.
            self.after_write = Some(match self.keeps_itself() {
                true => Waiting::writing(intent),
                false => Waiting::asking(intent),
            });
        } else if self.keeps_itself() && self.start_write(controller, events, Purpose::Autosave) {
            self.after_write = Some(Waiting::writing(intent));
        } else {
            self.question = Some(Question::about(intent));
            self.follow_clients(controller);
        }
    }

    /// Запись, которой ждала просьба, кончилась — чья бы она ни была: окна, самого автосохранения или чужой программы.
    pub(super) fn follow_waiting(
        &mut self,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let Some(waiting) = self.after_write else {
            return;
        };
        let is_writing = controller.save_in_progress() || controller.is_counting();
        if is_writing || self.late.is_some() || self.dialogs.is_open() {
            return;
        }
        // Чего нет в файле, кроме недотянутого рукой: его не записать, сколько ни пиши.
        let has_work = !has_nothing_to_lose(controller.host().file_state());
        match controller.save_state() {
            SaveState::Saving => {}
            SaveState::Saved | SaveState::NeverSaved => {
                self.after_write = None;
                self.request(waiting.intent, controller, events);
            }
            // Документ успел измениться: без ещё одной записи пропали бы правки, сделанные во время этой.
            SaveState::Dirty if has_work && waiting.leftover == Leftover::Write => {
                if !self.start_write(controller, events, Purpose::User) {
                    self.return_to_question();
                }
            }
            SaveState::Dirty | SaveState::SaveFailed => self.return_to_question(),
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
        if let Some(intent) = self.question.take().map(|question| question.intent) {
            self.request(intent, controller, events);
        }
    }

    /// Закрывает окно, когда работа ляжет туда, куда сейчас укажет человек.
    pub fn close_after_saving_as(
        &mut self,
        project_name: &str,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        self.after_write = Some(Waiting::writing(PendingIntent::CloseWindow));
        self.ask_where_to_save(project_name, controller, events);
    }

    /// Закрывает окно вместе с работой, которую сберечь негде: человек об этом знает.
    pub fn close_losing_all(&mut self, controller: &WindowController) {
        self.parted_at = Some(controller.known_work());
        self.close_approved = true;
    }

    /// Записывает ли проект себя сам: включено автосохранение, есть куда писать и писать туда можно.
    fn keeps_itself(&self) -> bool {
        self.autosave_enabled() && self.has_file() && self.home.trouble().is_none()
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
