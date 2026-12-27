//! Жест пользователя: живой предпросмотр документа и одна запись истории на весь жест.
//!
//! Жест открывается нажатием (перетаскивание слайдера, позже — перетаскивание клипа)
//! и заканчивается отпусканием, отменой по Escape или сменой проекта.
//! Пока жест открыт, изменения документа не создают записей истории: пользователь видит
//! предпросмотр, а единственная запись появляется на подтверждении.
//!
//! Перетаскивание на таймлайне показывает себя предпросмотром: каждый кадр — это документ
//! на момент нажатия плюс одна правка. Итог зависит только от того, где мышь сейчас. Если бы
//! кадр правил то, что оставил прошлый, на пути мыши терялись бы ключи, переходы и места соседей.
//!
//! Пока жест открыт, команды той же руки считаются его частью. Так в истории не остаётся половинок, а отмена жеста
//! возвращает документ к состоянию на курсоре истории — то есть к состоянию до его начала —
//! и записи истории не трогает вовсе.
//!
//! Правка не от этой руки — разобранный файл, ответ службы — приходит отдельным входом контроллера
//! (`apply_beside_gesture`). Она сразу подтверждена и лежит под жестом, а жест повторяется поверх:
//! Escape возвращает только то, что делала рука.
//!
//! Удаление объекта во время жеста подчиняется тому же правилу: удаление входит в жест,
//! поэтому Escape возвращает и его тоже. Если объект исчез, следующие обновления жеста
//! получают обычную причину отказа («клипа больше нет»), и интерфейс показывает её.

use crate::model::project::Project;
// Импортируем описание изменения и ревизию документа.
use super::command::EditorCommand;
use super::outcome::{DocumentChange, DocumentRevision};

// Открытый жест: что он уже изменил и на какой ревизии начался.
#[derive(Debug)]
pub struct OpenGesture {
    // Изменения жеста: из них собирается описание единственной записи истории.
    changes: Vec<DocumentChange>,
    /// Команды руки по порядку: по ним жест повторяется поверх чужой правки.
    steps: Vec<EditorCommand>,
    /// Документ, к которому применяется предпросмотр. Пока предпросмотра не было, его нет.
    base: Option<Project>,
    /// Последний кадр предпросмотра: команда и то, что она изменила в документе.
    shown: Option<(EditorCommand, DocumentChange)>,
    // Ревизия на момент начала: по ней видно, изменил ли жест документ вообще.
    revision_at_begin: DocumentRevision,
}

// Реализация открытого жеста: накопление изменений и итог.
impl OpenGesture {
    // Открываем жест на текущей ревизии документа.
    pub fn begin(revision_at_begin: DocumentRevision) -> Self {
        // Жест начинается без единого изменения: его может и не случиться.
        Self {
            // Список изменений пуст.
            changes: Vec::new(),
            steps: Vec::new(),
            base: None,
            shown: None,
            // Запоминаем ревизию, чтобы отличить движение от простого нажатия.
            revision_at_begin,
        }
    }

    pub fn base(&self) -> Option<&Project> {
        self.base.as_ref()
    }

    pub(crate) fn base_mut(&mut self) -> Option<&mut Project> {
        self.base.as_mut()
    }

    /// Первый кадр предпросмотра запоминает документ, следующие считаются от него же.
    pub(crate) fn base_or_remember(&mut self, document: &Project) -> &Project {
        self.base.get_or_insert_with(|| document.clone())
    }

    /// Новый кадр предпросмотра заменяет прошлый, а не добавляется к нему.
    pub(crate) fn show(&mut self, command: EditorCommand, change: DocumentChange) {
        self.shown = Some((command, change));
    }

    /// Предпросмотра на экране больше нет: документ снова такой, каким был до жеста.
    pub(crate) fn show_nothing(&mut self) {
        self.shown = None;
    }

    pub fn shown_command(&self) -> Option<&EditorCommand> {
        self.shown.as_ref().map(|(command, _)| command)
    }

    // Запоминаем изменение, которое жест внёс в документ.
    pub(crate) fn note(&mut self, change: &DocumentChange) {
        // Одинаковые изменения не повторяются: сотня кадров перетаскивания затрагивает
        // один и тот же объект и описывается одной записью, а не сотней.
        if !self.changes.contains(change) {
            // Новое для жеста изменение попадает в описание.
            self.changes.push(change.clone());
        }
    }

    /// Запоминает команду руки, чтобы её можно было повторить.
    pub(crate) fn remember_step(&mut self, command: EditorCommand) {
        self.steps.push(command);
    }

    /// Кладёт жест на другой документ и возвращает то, что теперь видно.
    ///
    /// Шаг, которому больше не за что взяться (чужая правка убрала клип), пропускается: остаток жеста
    /// от этого не страдает. `apply` — обычное применение команды.
    pub(crate) fn replay_on(
        &mut self,
        confirmed: &Project,
        apply: impl Fn(&mut Project, EditorCommand) -> Option<DocumentChange>,
    ) -> Project {
        let mut document = confirmed.clone();
        self.changes.clear();
        for step in std::mem::take(&mut self.steps) {
            if let Some(change) = apply(&mut document, step.clone()) {
                self.note(&change);
                self.steps.push(step);
            }
        }
        if self.base.is_some() {
            self.base = Some(document.clone());
        }
        if let Some((command, _)) = self.shown.take()
            && let Some(change) = apply(&mut document, command.clone())
        {
            self.show(command, change);
        }
        document
    }

    /// Чужая правка сдвинула ревизию, а рука ещё ничего не изменила: жест считается с новой.
    pub(crate) fn restart_at(&mut self, revision: DocumentRevision) {
        self.revision_at_begin = revision;
    }

    // Изменился ли документ с начала жеста.
    pub fn changed_since(&self, revision: DocumentRevision) -> bool {
        // Ревизия растёт только на настоящем изменении, поэтому сравнение точное и дешёвое.
        revision != self.revision_at_begin
    }

    // Описание всего жеста для единственной записи истории.
    pub fn take_description(self) -> DocumentChange {
        // Схлопываем накопленные изменения: пустой жест остаётся no-op.
        let mut changes = self.changes;
        changes.extend(self.shown.map(|(_, change)| change));
        DocumentChange::group(changes)
    }
}

// Итог завершения жеста для интерфейса.
#[derive(Debug, Clone, PartialEq)]
pub enum GestureOutcome {
    // Жест подтверждён и стал одной записью истории.
    Committed(DocumentChange),
    // Жест ничего не изменил: истории он не коснулся.
    NothingChanged,
    // Жест отменён: документ вернулся к состоянию до его начала.
    Cancelled,
    // Жест уже закрыт: сигнал о конце пришёл от устаревшего кадра.
    // Так бывает, когда Escape отменил жест, а панель подтвердила отпускание мыши следующим кадром.
    AlreadyClosed,
}

// Причина отказа начала жеста.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureError {
    // Жест уже открыт: вложенные жесты не поддерживаются.
    // Один указатель не может вести два жеста, поэтому это признак ошибки связи панели и контроллера.
    AlreadyOpen,
}
