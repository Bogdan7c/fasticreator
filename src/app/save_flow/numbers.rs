//! Счёт выданных номеров в файле проекта: его дописывают молча и отдельно от документа.
//!
//! Объект завели и отменили — содержимое прежнее, сохранять человеку нечего, а номер другой клиент уже видел. После открытия
//! файла он не должен достаться новому объекту. Человек этой записи не просил, поэтому о ней не говорят, отказ её не
//! повторяют, а файл, который успела поменять другая программа, не трогают.
use super::{PendingIntent, SaveEvent, SaveFlow, Waiting, WindowController};
use crate::{editor::AutosaveScope, saving::SaveReason};

/// Ради чего пишут файл.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    /// Попросил человек.
    User,
    /// Подошёл срок автосохранения.
    Autosave,
    /// Работа человека уже в файле, и остался один счёт номеров.
    Counter,
}

impl Purpose {
    /// Что берут в файл без просьбы. `None` — попросил человек, и пишут всё.
    pub(super) const fn autosave_scope(self) -> Option<AutosaveScope> {
        match self {
            Self::User => None,
            Self::Autosave => Some(AutosaveScope::Everything),
            Self::Counter => Some(AutosaveScope::Counter),
        }
    }

    pub(super) const fn reason(self) -> SaveReason {
        match self {
            Self::User => SaveReason::User,
            Self::Autosave | Self::Counter => SaveReason::Autosave,
        }
    }
}

impl SaveFlow {
    /// Терять человеку нечего: дописывает счёт, если он отстал, и делает то, о чём просили.
    pub(super) fn finish_with_project(
        &mut self,
        intent: PendingIntent,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let is_behind = self.has_file() && controller.has_unkept_numbers();
        let is_counting = controller.is_counting();
        if is_counting || is_behind && self.start_write(controller, events, Purpose::Counter) {
            self.after_write = Some(Waiting::writing(intent));
        } else {
            self.run_intent(intent, controller, events);
        }
    }

    /// Счёт в файле или остаётся прежним — человека это не держит.
    pub(super) fn continue_after_counter(
        &mut self,
        controller: &mut WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        // Пока счёт дописывался, человек мог сохранить и сам: дальше пойдут после его записи.
        if controller.save_in_progress() {
            return;
        }
        if let Some(waiting) = self.after_write.take() {
            self.request(waiting.intent, controller, events);
        }
    }
}
