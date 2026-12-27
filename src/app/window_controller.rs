//! Окно как клиент документа: правит его и читает из того места, куда человек смотрит.
//!
//! Документ принадлежит [`EditorController`], взгляд — окну ([`ClientView`]). Здесь они встречаются: каждая команда уходит
//! с открытым местом, а панели и плеер получают готовое чтение этого же места. Перейти в другой монтаж, вид или формат —
//! значит перечитать документ, а не изменить его.

use crate::editor::{
    AutosaveBegin, AutosaveScope, CommandError, CommandOutcome, DocumentOrigin, DocumentRevision,
    EditorCommand, EditorController, GestureError, GestureOutcome, HistoryError, HistoryOutcome,
    SaveBegin, SaveState, SaveTarget, SaveTicket,
};
use crate::model::{
    knowledge::{Knowledge, KnownProject},
    project::{Place, PlaceGone, Project, SequenceId},
    readings::Readings,
    window_view::WindowView,
};
use crate::state::client_view::ClientView;
use std::{cell::RefCell, ops::Deref, sync::Arc, time::SystemTime};

/// Какой документ сейчас виден в окне. Меняется от правки, от каждого кадра жеста и от перехода в другое место.
///
/// С версией документа не связана: ту двигают только подтверждённые правки, и отвечает она на другой вопрос.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct SeenVersion(u64);

/// Почему окно никуда не перешло.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MoveError {
    /// Сначала надо закончить перетаскивание: рука ведёт клип открытого монтажа.
    GestureOpen,
    Gone(PlaceGone),
}

#[derive(Debug)]
pub struct WindowController {
    editor: EditorController,
    view: ClientView,
    readings: Readings,
    /// Чтения мест, которых сейчас на экране нет: показанному место в памяти они не занимают.
    elsewhere: RefCell<Readings>,
    /// Документ с открытым жестом, каким он виден с места окна.
    seen: Arc<Project>,
    /// То же без кадра предпросмотра: от этого считают перетаскивание.
    before_preview: Arc<Project>,
    version: SeenVersion,
    /// На экране недотянутое: рука ведёт вещь, и подтверждённый документ с увиденным расходится.
    hand_is_ahead: bool,
    /// Какой взгляд записан в файле проекта и какой пишется сейчас. Сохранности проекта это не касается: разницу
    /// запишет следующее сохранение, а если оно само по себе не понадобится — автосохранение.
    kept_view: WindowView,
    writing_view: Option<(SaveTicket, WindowView)>,
}

/// Всё, что от взгляда не зависит, читают у самого владельца документа.
impl Deref for WindowController {
    type Target = EditorController;

    fn deref(&self) -> &EditorController {
        &self.editor
    }
}

impl WindowController {
    pub fn new(editor: EditorController) -> Self {
        let nothing = Arc::new(editor.document().clone());
        let mut controller = Self {
            editor,
            view: ClientView::default(),
            readings: Readings::default(),
            elsewhere: RefCell::default(),
            seen: Arc::clone(&nothing),
            before_preview: nothing,
            version: SeenVersion::default(),
            hand_is_ahead: false,
            kept_view: WindowView::USUAL,
            writing_view: None,
        };
        controller.read_again();
        controller
    }

    /// Документ, каким он виден в окне: вместе с жестом, в открытом виде и формате.
    pub fn document(&self) -> &Project {
        &self.seen
    }

    /// Тот же документ, каким он хранится: с жестом, но без взгляда. На нём примеряют правки.
    pub fn stored_document(&self) -> &Project {
        self.editor.document()
    }

    /// Документ вместе с посчитанным о нём: так его показывают.
    pub fn known(&self) -> KnownProject<'_> {
        KnownProject::new(self.document(), self.editor.knowledge())
    }

    /// Документ, от которого считается перетаскивание: кадр предпросмотра в него не входит.
    pub fn document_before_preview(&self) -> &Project {
        &self.before_preview
    }

    pub(super) const fn seen_version(&self) -> SeenVersion {
        self.version
    }

    pub const fn view(&self) -> &ClientView {
        &self.view
    }

    pub(super) const fn view_mut(&mut self) -> &mut ClientView {
        &mut self.view
    }

    pub const fn place(&self) -> Place {
        self.view.place()
    }

    /// Документ, каким он виден из места `place`. Служба отвечает не сразу, и её ответ относится к тому месту, откуда
    /// спросили, а не к тому, что открыли с тех пор.
    pub(super) fn read_from(&self, place: Place) -> Result<Arc<Project>, PlaceGone> {
        if place == self.place() {
            return Ok(Arc::clone(&self.seen));
        }
        let (document, knowledge) = (self.editor.document(), self.editor.knowledge());
        let mut readings = self.elsewhere.borrow_mut();
        readings.read(document, place, knowledge)
    }

    /// Перечитывает документ после любой его перемены. Если место убрали, окно оказывается в ближайшем к нему.
    fn read_again(&mut self) {
        let knowledge = self.editor.knowledge();
        let mut read = |document: &Project, place: Place| {
            let place = document.nearest_place(place);
            let seen = self.readings.read(document, place, knowledge);
            // Ближайшее место есть всегда, поэтому запасной путь — документ как он хранится.
            seen.unwrap_or_else(|_| Arc::new(document.clone()))
        };
        let seen = read(self.editor.document(), self.view.place());
        self.view.stand_at(seen.place());
        self.before_preview = read(self.editor.document_before_preview(), self.view.place());
        self.seen = seen;
        self.hand_is_ahead = self.editor.gesture_active()
            && self.editor.document() != self.editor.confirmed_document();
    }

    /// То же после того, что меняет увиденное.
    fn follow(&mut self) {
        let before = Arc::clone(&self.seen);
        self.read_again();
        if !self.seen.is_same(&before) {
            self.version.0 += 1;
        }
    }

    /// Переходит в другое место. Документ, его версия, история и сохранность остаются прежними.
    pub(super) fn go_to(&mut self, place: Place) -> Result<(), MoveError> {
        if self.editor.gesture_active() {
            return Err(MoveError::GestureOpen);
        }
        self.editor
            .document()
            .check_place(place)
            .map_err(MoveError::Gone)?;
        self.editor.finish_typing();
        self.view.stand_at(place);
        self.follow();
        Ok(())
    }

    /// Дорога в окне догоняет открытое место. Отдаёт монтаж, из которого ушли, если он сменился.
    pub(super) fn catch_up_with_view(&mut self) -> Option<SequenceId> {
        self.view.catch_up(&self.seen)
    }

    /// Применяет команду там, куда смотрит окно.
    #[cfg(test)]
    pub fn apply(&mut self, command: EditorCommand) -> Result<CommandOutcome, CommandError> {
        self.apply_at(self.place(), command)
    }

    /// Применяет команду в месте `place`: ответ службы пришёл, а человек уже открыл другое.
    pub(super) fn apply_at(
        &mut self,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let outcome = self.editor.apply(place, command);
        self.follow();
        outcome
    }

    /// Правка не от той руки, что держит жест: файл разобрался, служба ответила. `place` — откуда её просили.
    pub(super) fn apply_beside_gesture(
        &mut self,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let outcome = self.editor.apply_beside_gesture(place, command);
        self.follow();
        outcome
    }

    /// Дописывает правку, сделанную в месте `place` к версии `since`.
    pub(super) fn complete(
        &mut self,
        since: DocumentRevision,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let outcome = self.editor.complete(since, place, command);
        self.follow();
        outcome
    }

    pub(super) fn preview(
        &mut self,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let outcome = self.editor.preview(self.place(), command);
        self.follow();
        outcome
    }

    pub(super) fn preview_nothing(&mut self) {
        self.editor.preview_nothing();
        self.follow();
    }

    pub(super) fn begin_gesture(&mut self) -> Result<(), GestureError> {
        self.editor.begin_gesture(self.place())
    }

    pub(super) fn commit_gesture(&mut self) -> GestureOutcome {
        let outcome = self.editor.commit_gesture();
        self.follow();
        outcome
    }

    pub(super) fn cancel_gesture(&mut self) -> GestureOutcome {
        let outcome = self.editor.cancel_gesture();
        self.follow();
        outcome
    }

    pub(super) fn finish_typing(&mut self) {
        self.editor.finish_typing();
    }

    pub(super) fn undo(&mut self) -> Result<HistoryOutcome, HistoryError> {
        let outcome = self.editor.undo();
        self.go_after(&outcome);
        outcome
    }

    pub(super) fn redo(&mut self) -> Result<HistoryOutcome, HistoryError> {
        let outcome = self.editor.redo();
        self.go_after(&outcome);
        outcome
    }

    /// Шаг истории приводит окно туда, где правку делали.
    fn go_after(&mut self, outcome: &Result<HistoryOutcome, HistoryError>) {
        if let Ok(HistoryOutcome::Restored(step)) = outcome {
            self.view.stand_at(step.place());
        }
        self.follow();
    }

    /// Принимает ответы служб. Документ от них не меняется, а увиденное может: клип услышал песню, стрелка в другом
    /// формате нашла свой предмет на выправленном кадре.
    pub(super) fn learn(&mut self, knowledge: Knowledge) {
        self.editor.learn(knowledge);
        self.follow();
    }

    /// Открывает другой проект. Смотреть на него начинают с начала, а остальное — как помнит его файл.
    pub(super) fn replace_document(
        &mut self,
        document: Project,
        origin: DocumentOrigin,
        view: WindowView,
    ) {
        self.editor.replace_document(document, origin);
        self.view = ClientView::default();
        self.view.draw_in(view.preview_quality);
        self.kept_view = view;
        self.writing_view = None;
        self.follow();
    }

    /// Сохранность, какой её видит человек. Сам документ судит по подтверждённому, а недотянутого в файле нет: окно этого не
    /// скрывает и перед закрытием спрашивает.
    pub fn save_state(&self) -> SaveState {
        match self.editor.save_state() {
            SaveState::Saved | SaveState::NeverSaved if self.hand_is_ahead => SaveState::Dirty,
            state => state,
        }
    }

    /// Смотрят не так, как записано в файле проекта.
    pub(super) fn has_unkept_view(&self) -> bool {
        self.view.kept() != self.kept_view
    }

    pub(super) fn begin_save(&mut self, target: SaveTarget) -> Option<SaveBegin> {
        let begin = self.editor.begin_save(target)?;
        self.writing_view = Some((begin.ticket, self.view.kept()));
        Some(begin)
    }

    /// То же без просьбы человека. Документ мог и не измениться: тогда пишут ради одного взгляда или одного счёта номеров.
    pub(super) fn begin_autosave(&mut self, scope: AutosaveScope) -> Option<AutosaveBegin> {
        if scope == AutosaveScope::Everything && self.has_unkept_view() {
            let begin = self.begin_save(SaveTarget::OwnFile);
            return begin.map(AutosaveBegin::Project);
        }
        self.editor.begin_autosave(scope)
    }

    pub(super) fn complete_save(&mut self, ticket: SaveTicket, written_at: SystemTime) -> bool {
        let written = self.writing_view.take_if(|(known, _)| *known == ticket);
        if let Some((_, view)) = written {
            self.kept_view = view;
        }
        self.editor.complete_save(ticket, written_at)
    }

    pub(super) fn fail_save(&mut self, ticket: SaveTicket) -> bool {
        self.editor.fail_save(ticket)
    }
}
