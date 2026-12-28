//! Отмена и повтор: каждый шагает по своим правкам.
use super::EditorController;
use crate::editor::{
    aside::Outdated,
    author::{Author, Signature},
    history::{Direction, HistoryError, HistoryOutcome},
    history_step::{HistoryStep, PreparedStep},
    outcome::{CommandOutcome, Snapshots},
    weights::Measured,
};

impl EditorController {
    // Отменяем последнее изменение.
    pub fn undo(&mut self) -> Result<HistoryOutcome, HistoryError> {
        self.undo_by(&Signature::OWNER)
    }

    // Повторяем отменённое изменение.
    pub fn redo(&mut self) -> Result<HistoryOutcome, HistoryError> {
        self.redo_by(&Signature::OWNER)
    }

    /// Отменяет последнюю правку этого автора, не трогая чужих. Сама отмена — такая же версия документа и тоже оставляет
    /// записи.
    pub fn undo_by(&mut self, signature: &Signature) -> Result<HistoryOutcome, HistoryError> {
        self.step_through_history(signature, Direction::Back)
    }

    pub fn redo_by(&mut self, signature: &Signature) -> Result<HistoryOutcome, HistoryError> {
        self.step_through_history(signature, Direction::Forward)
    }

    fn step_through_history(
        &mut self,
        signature: &Signature,
        direction: Direction,
    ) -> Result<HistoryOutcome, HistoryError> {
        self.finish_typing_by(signature.author);
        let Some(step) = self.history_step(signature.author, direction)? else {
            return Ok(HistoryOutcome::NothingToDo);
        };
        let prepared = match step.prepare() {
            Ok(prepared) => prepared,
            Err(conflict) => return Ok(HistoryOutcome::Disputed(conflict)),
        };
        let done = self.publish_step(prepared, signature);
        debug_assert!(done.is_ok(), "между подготовкой и выпуском ничего не было");
        Ok(done.map_or(HistoryOutcome::NothingToDo, HistoryOutcome::Restored))
    }

    /// Шаг, который предстоит этому автору. Готовить его можно и вне замка. `None` — шагать некуда.
    pub fn history_step(
        &self,
        author: Author,
        direction: Direction,
    ) -> Result<Option<HistoryStep>, HistoryError> {
        // Пока открыт его жест, шагать некуда: предпросмотр ещё не стал записью истории. Чужой жест не мешает, его
        // пересчитают.
        if self.gestures.contains_key(&author) {
            return Err(HistoryError::GestureOpen);
        }
        let step = self.history.next(author, direction).map(|reversal| {
            let has_foreign = self
                .versions
                .has_foreign_after(reversal.published(), author);
            HistoryStep {
                author,
                current: self.confirmed.clone(),
                revision: self.revision,
                foreign: has_foreign.then(|| self.versions.records()),
                knowledge: self.knowledge.clone(),
                saved: self.savepoint.saved(),
                reversal,
            }
        });
        Ok(step)
    }

    /// Выпускает готовый шаг. Отказ — документ тем временем ушёл вперёд, и готовить надо заново.
    pub fn publish_step(
        &mut self,
        step: PreparedStep,
        signature: &Signature,
    ) -> Result<CommandOutcome, Outdated> {
        let released = self.release_step(step, signature);
        self.finish_chores();
        released
    }

    /// То же, но чужие жесты и лишнее прошлое ждут, пока до них дойдут: [`Self::next_chore`].
    pub fn release_step(
        &mut self,
        mut step: PreparedStep,
        signature: &Signature,
    ) -> Result<CommandOutcome, Outdated> {
        let is_known = self.history.has(&step.reversal);
        let is_current =
            step.revision == self.revision && step.author == signature.author && is_known;
        // Шаг сводят с чужими правками, и документ мог завести при этом новое: звуковую половину копии, дорожку под ней. Номера
        // у него обязаны стать занятыми, иначе следующая правка раздала бы их ещё раз.
        if !is_current || step.document.confirm_numbers().is_err() {
            self.leave(step);
            return Err(Outdated);
        }
        let PreparedStep {
            reversal,
            document,
            foreseen,
            before: replaced,
            ..
        } = step;
        self.leave(replaced);
        self.finish_typing_by(signature.author);
        let before = self.confirmed.clone();
        let foreseen = self.expect(foreseen);
        self.issue(signature, document, foreseen);
        let after = self.confirmed.clone();
        let snapshots = [before.clone(), after.clone()];
        let published = (self.revision, signature.operation.clone());
        self.history
            .turn(&reversal, snapshots, published, &mut self.memory);
        self.memory.expect(Measured::default());
        // Описываем, какое изменение отменено (или повторено) и где его делали.
        let snapshots = Snapshots { before, after };
        let (place, change) = (reversal.place, reversal.change.clone());
        self.leave(reversal);
        Ok(CommandOutcome::new(self.revision, place, change, snapshots))
    }

    // Есть ли что отменять: открытый жест гасит кнопку, потому что запись ещё не готова.
    pub fn can_undo(&self) -> bool {
        self.can_step(Author::OWNER, Direction::Back)
    }

    // Есть ли что повторять: правило доступности то же, что у отмены.
    pub fn can_redo(&self) -> bool {
        self.can_step(Author::OWNER, Direction::Forward)
    }

    /// Есть ли этому автору куда шагнуть. Не задел бы шаг чужой работы, узнают, только готовя его.
    pub fn can_step(&self, author: Author, direction: Direction) -> bool {
        !self.gestures.contains_key(&author) && self.history.can_step(author, direction)
    }
}
