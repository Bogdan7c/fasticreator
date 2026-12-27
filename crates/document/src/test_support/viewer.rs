//! Клиент для проверок: правит документ из одного места и видит его оттуда же, как человек за окном.
use crate::{
    editor::{
        CommandError, CommandOutcome, DocumentOrigin, DocumentRevision, EditorCommand,
        EditorController, GestureError, GestureOutcome, HistoryError, HistoryLimits,
        HistoryOutcome,
    },
    model::{
        knowledge::{Knowledge, KnownProject},
        project::{Place, PlaceGone, Project, SequenceId},
        readings::Readings,
    },
};
use property::Id;
use std::{ops::Deref, sync::Arc};

pub struct Viewer {
    editor: EditorController,
    place: Place,
    readings: Readings,
    seen: Arc<Project>,
    before_preview: Arc<Project>,
}

/// Всё, что от взгляда не зависит, читают у самого владельца документа.
impl Deref for Viewer {
    type Target = EditorController;

    fn deref(&self) -> &EditorController {
        &self.editor
    }
}

impl Viewer {
    pub fn new(document: Project) -> Self {
        Self::over(EditorController::new(document))
    }

    pub fn with_history(document: Project, limits: HistoryLimits) -> Self {
        Self::over(EditorController::with_history(document, limits))
    }

    pub fn over(editor: EditorController) -> Self {
        let nothing = Arc::new(editor.document().clone());
        let mut viewer = Self {
            editor,
            place: Place::MAIN,
            readings: Readings::default(),
            seen: Arc::clone(&nothing),
            before_preview: nothing,
        };
        viewer.look_again();
        viewer
    }

    /// Владелец документа без взгляда: запись файла и правки в чужом месте.
    pub const fn editor_mut(&mut self) -> &mut EditorController {
        &mut self.editor
    }

    pub const fn place(&self) -> Place {
        self.place
    }

    pub fn document(&self) -> &Project {
        &self.seen
    }

    pub fn known(&self) -> KnownProject<'_> {
        KnownProject::new(self.document(), self.editor.knowledge())
    }

    pub fn document_before_preview(&self) -> &Project {
        &self.before_preview
    }

    /// Перечитывает документ. Если место пропало, смотрит из ближайшего.
    pub fn look_again(&mut self) {
        let knowledge = self.editor.knowledge();
        let mut read = |document: &Project, place| {
            let place = document.nearest_place(place);
            let seen = self.readings.read(document, place, knowledge);
            seen.expect("ближайшее место есть")
        };
        self.seen = read(self.editor.document(), self.place);
        self.place = self.seen.place();
        self.before_preview = read(self.editor.document_before_preview(), self.place);
    }

    pub fn go_to(&mut self, place: Place) -> Result<(), PlaceGone> {
        self.editor.document().check_place(place)?;
        self.editor.finish_typing();
        self.place = place;
        self.look_again();
        Ok(())
    }

    pub fn enter_sequence(&mut self, sequence: SequenceId) -> Result<(), PlaceGone> {
        self.go_to(Place {
            format: self.place.format,
            ..Place::of(sequence)
        })
    }

    pub fn wear_look(&mut self, look: Option<Id>) -> Result<(), PlaceGone> {
        self.go_to(Place { look, ..self.place })
    }

    pub fn wear_format(&mut self, format: Option<Id>) -> Result<(), PlaceGone> {
        self.go_to(Place {
            format,
            ..self.place
        })
    }

    pub fn apply(&mut self, command: EditorCommand) -> Result<CommandOutcome, CommandError> {
        let outcome = self.editor.apply(self.place, command);
        self.look_again();
        outcome
    }

    pub fn apply_beside_gesture(
        &mut self,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let outcome = self.editor.apply_beside_gesture(self.place, command);
        self.look_again();
        outcome
    }

    pub fn complete(
        &mut self,
        since: DocumentRevision,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let outcome = self.editor.complete(since, self.place, command);
        self.look_again();
        outcome
    }

    pub fn preview(&mut self, command: EditorCommand) -> Result<CommandOutcome, CommandError> {
        let outcome = self.editor.preview(self.place, command);
        self.look_again();
        outcome
    }

    pub fn preview_nothing(&mut self) {
        self.editor.preview_nothing();
        self.look_again();
    }

    pub fn begin_gesture(&mut self) -> Result<(), GestureError> {
        self.editor.begin_gesture(self.place)
    }

    pub fn commit_gesture(&mut self) -> GestureOutcome {
        let outcome = self.editor.commit_gesture();
        self.look_again();
        outcome
    }

    pub fn cancel_gesture(&mut self) -> GestureOutcome {
        let outcome = self.editor.cancel_gesture();
        self.look_again();
        outcome
    }

    pub fn undo(&mut self) -> Result<HistoryOutcome, HistoryError> {
        let outcome = self.editor.undo();
        self.follow(&outcome);
        outcome
    }

    pub fn redo(&mut self) -> Result<HistoryOutcome, HistoryError> {
        let outcome = self.editor.redo();
        self.follow(&outcome);
        outcome
    }

    /// Шаг истории приводит туда, где правку делали.
    fn follow(&mut self, outcome: &Result<HistoryOutcome, HistoryError>) {
        if let Ok(HistoryOutcome::Restored(step)) = outcome {
            self.place = step.place();
        }
        self.look_again();
    }

    pub fn finish_typing(&mut self) {
        self.editor.finish_typing();
    }

    pub fn learn(&mut self, knowledge: Knowledge) {
        self.editor.learn(knowledge);
        self.look_again();
    }

    pub fn replace_document(
        &mut self,
        document: Project,
        origin: DocumentOrigin,
    ) -> DocumentRevision {
        let revision = self.editor.replace_document(document, origin);
        self.place = Place::MAIN;
        self.look_again();
        revision
    }
}
