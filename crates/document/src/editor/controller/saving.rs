//! Запись документа в файл. Пишут только подтверждённое: чей бы жест ни был открыт, в файл он не попадает, и «не сохранено»
//! о нём не говорит.
use super::EditorController;
use crate::{
    editor::savepoint::{
        AutosaveBegin, AutosaveScope, SaveBegin, SaveState, SaveTarget, SaveTicket,
    },
    model::{
        identity::{ProjectId, ProjectIdentity},
        project::Project,
    },
};
use std::{sync::Arc, time::SystemTime};

impl EditorController {
    // Состояние сохранности документа для шапки окна.
    pub fn save_state(&self) -> SaveState {
        // Шапка показывает словами то, что известно контрольной точке.
        self.savepoint.state()
    }

    // Отдаём время последней успешной записи.
    pub fn saved_at(&self) -> Option<SystemTime> {
        // Время приходит от успешной записи, а не от часов отрисовки.
        self.savepoint.saved_at()
    }

    // Идёт ли запись файла прямо сейчас.
    pub fn save_in_progress(&self) -> bool {
        // Пока запись идёт, вторую запускать нельзя: две записи одного документа не нужны.
        self.savepoint.is_write_pending()
    }

    /// Есть ли в документе то, чего нет в файле, что бы сейчас ни происходило с самой записью. `None` — документ с файлом ещё
    /// не сверили: это дело впереди.
    pub fn has_unsaved(&self) -> Option<bool> {
        let is_known = self.savepoint.is_compared();
        is_known.then(|| self.savepoint.is_dirty())
    }

    /// На диске увидели, что в файле этой работы больше нет. Ответ — было ли это новостью.
    pub const fn work_left_its_file(&mut self) -> bool {
        self.savepoint.leaves_its_file()
    }

    /// В файле снова то, что в нём оставили.
    pub fn work_is_back_in_its_file(&mut self) {
        self.savepoint.returns_to_its_file(&self.confirmed);
        self.finish_chores();
    }

    /// Документ, который лежит в файле. `None` — файла ещё нет.
    pub fn document_in_file(&self) -> Option<&Arc<Project>> {
        self.savepoint.in_file()
    }

    // Начинаем запись документа в файл.
    // Возвращаем метку и снимок документа; отказ приходит, если запись уже идёт.
    pub fn begin_save(&mut self, target: SaveTarget) -> Option<SaveBegin> {
        let copy = self.copies_itself(target).then(|| self.fresh_identity());
        self.begin_save_naming(target, copy.flatten())
    }

    /// То же, когда личность для независимой копии уже достали: под замком порт не спрашивают.
    pub fn begin_save_naming(
        &mut self,
        target: SaveTarget,
        copy: Option<ProjectId>,
    ) -> Option<SaveBegin> {
        // Вторая запись поверх идущей не начинается: состояние честно остаётся «идёт запись».
        if self.savepoint.is_write_pending() {
            return None;
        }
        // Снимок документа берёт контрольная точка: он же станет эталоном после успеха.
        let is_copy = self.copies_itself(target);
        let own = self.savepoint.identity();
        let identity = if is_copy {
            copy.map(|copy| own.map_or(ProjectIdentity::new(copy), |own| own.copied_as(copy)))
        } else {
            own
        };
        Some(self.savepoint.begin_write(&self.confirmed, identity))
    }

    /// Станет ли записанное отдельным проектом. Проект, которого в файле ещё не было, никого не копирует: этот файл у него
    /// первый.
    pub fn copies_itself(&self, target: SaveTarget) -> bool {
        target == SaveTarget::OtherFile && self.savepoint.has_file()
    }

    /// Кто этот проект. `None` — его не назвали: порта личностей у контроллера нет, а в файле её не было.
    pub const fn identity(&self) -> Option<ProjectIdentity> {
        self.savepoint.identity()
    }

    pub(super) fn fresh_identity(&self) -> Option<ProjectId> {
        self.identities.as_ref().map(|port| port.fresh())
    }

    /// Документ в файле, а счёт номеров в нём отстал: записать стоит, но «не сохранено» это не значит. Пока открыт жест, о
    /// его номерах говорить рано: он может кончиться ничем.
    pub fn has_unkept_numbers(&self) -> bool {
        self.gestures.is_empty() && self.savepoint.has_unkept_numbers(&self.confirmed)
    }

    /// Дописывают ли этот счёт прямо сейчас. Это не сохранение: ни «идёт запись», ни отказа человек не увидит.
    pub const fn is_counting(&self) -> bool {
        self.savepoint.is_counting()
    }

    /// Начинает автосохранение. Оно случается само, в том числе посреди движения руки, поэтому пишет
    /// последнее подтверждённое состояние: вещь на полпути или непринятая обрезка в файл не попадает.
    /// `None` — подтверждённого, чего ещё нет в файле, нет, либо запись уже идёт.
    pub fn begin_autosave(&mut self, scope: AutosaveScope) -> Option<AutosaveBegin> {
        if self.savepoint.is_write_pending() {
            return None;
        }
        if self.savepoint.is_up_to_date() {
            let has_settled = self.gestures.is_empty();
            let begin = has_settled.then(|| self.savepoint.begin_count(&self.confirmed));
            return begin.flatten().map(AutosaveBegin::Counter);
        }
        if scope == AutosaveScope::Counter {
            return None;
        }
        let identity = self.savepoint.identity();
        let begin = self.savepoint.begin_write(&self.confirmed, identity);
        Some(AutosaveBegin::Project(begin))
    }

    // Применяем успешную запись: эталоном становится именно записанный снимок.
    pub fn complete_save(&mut self, ticket: SaveTicket, written_at: SystemTime) -> bool {
        // Если документ ушёл вперёд во время записи, он останется несохранённым.
        let is_own = self.accept_save(ticket, written_at);
        self.finish_chores();
        is_own
    }

    /// То же, но с документом файл сверят потом: [`Self::next_chore`].
    pub fn accept_save(&mut self, ticket: SaveTicket, written_at: SystemTime) -> bool {
        // Прежнего содержимого файла больше нет, а держать его могла одна контрольная точка.
        self.leave(self.savepoint.saved());
        self.savepoint
            .complete_write(ticket, written_at, &self.confirmed)
    }

    // Применяем отказ записи: документ остаётся несохранённым.
    pub fn fail_save(&mut self, ticket: SaveTicket) -> bool {
        // Отказ относится только к своей записи: чужой ответ ничего не меняет.
        let is_own = self.refuse_save(ticket);
        self.finish_chores();
        is_own
    }

    /// То же, но с документом файл сверят потом: [`Self::next_chore`].
    pub fn refuse_save(&mut self, ticket: SaveTicket) -> bool {
        self.leave(self.savepoint.being_written());
        self.savepoint.fail_write(ticket, &self.confirmed)
    }
}
