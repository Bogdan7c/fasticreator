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
//! просто выбрасывает его снимок: подтверждённый документ всё это время лежал рядом нетронутым.
//!
//! Правка не от этой руки — разобранный файл, ответ службы — приходит отдельным входом контроллера
//! (`apply_beside_gesture`). Она сразу подтверждена и лежит под жестом, а жест повторяется поверх:
//! Escape возвращает только то, что делала рука.
//!
//! Удаление объекта во время жеста подчиняется тому же правилу: удаление входит в жест,
//! поэтому Escape возвращает и его тоже. Если объект исчез, следующие обновления жеста
//! получают обычную причину отказа («клипа больше нет»), и интерфейс показывает её.

use crate::model::{
    knowledge::Knowledge,
    project::{Place, Project},
};
// Импортируем описание изменения документа.
use super::command::EditorCommand;
use super::error::CommandError;
use super::outcome::{CommandOutcome, DocumentChange};

/// Открытый жест: где он начат, что рука уже сделала и как от этого выглядит документ.
///
/// Подтверждённый документ жест не трогает. То, что видно под рукой, — отдельный снимок поверх него.
#[derive(Debug)]
pub struct OpenGesture {
    /// Монтаж, вид и формат, в которых ведут рукой: с места на место жест не переходит.
    place: Place,
    // Изменения жеста: из них собирается описание единственной записи истории.
    changes: Vec<DocumentChange>,
    /// Команды руки по порядку: по ним жест повторяется поверх чужой правки.
    steps: Vec<EditorCommand>,
    /// Подтверждённый документ с шагами руки. От него считается каждый кадр предпросмотра.
    base: Project,
    /// Последний кадр предпросмотра: команда и то, что она изменила в документе.
    preview: Option<(EditorCommand, DocumentChange)>,
    /// То, что видно: `base` вместе с кадром предпросмотра.
    shown: Project,
    /// Менялось ли на экране хоть что-нибудь. Клип, который увели и вернули, на экране менялся.
    has_moved: bool,
}

// Реализация открытого жеста: накопление изменений и итог.
impl OpenGesture {
    /// Жест начинается без единого изменения: его может и не случиться.
    pub(crate) fn begin(place: Place, confirmed: &Project) -> Self {
        Self {
            place,
            changes: Vec::new(),
            steps: Vec::new(),
            base: confirmed.clone(),
            preview: None,
            shown: confirmed.clone(),
            has_moved: false,
        }
    }

    pub(crate) const fn place(&self) -> Place {
        self.place
    }

    /// Документ, от которого считается перетаскивание: кадр предпросмотра в него не входит.
    pub(crate) const fn base(&self) -> &Project {
        &self.base
    }

    /// Документ, каким он виден под рукой.
    pub(crate) const fn shown(&self) -> &Project {
        &self.shown
    }

    pub(crate) const fn has_moved(&self) -> bool {
        self.has_moved
    }

    /// Правка той же руки. Она входит в основу, а кадр предпросмотра ложится поверх: без этого её стёр бы следующий кадр,
    /// а неподвижная мышь потеряла бы сам перенос.
    pub(crate) fn step(
        &mut self,
        command: EditorCommand,
        apply: &impl Fn(&mut Project, EditorCommand) -> Result<DocumentChange, CommandError>,
    ) -> Result<DocumentChange, CommandError> {
        let change = apply(&mut self.base, command.clone())?;
        if !change.is_unchanged() {
            self.note(&change);
            self.steps.push(command);
            self.has_moved = true;
        }
        self.show_over_base(apply);
        Ok(change)
    }

    /// Новый кадр предпросмотра заменяет прошлый, а не добавляется к нему. Отвечает, изменилось ли то, что видно.
    pub(crate) fn preview(
        &mut self,
        command: EditorCommand,
        apply: &impl Fn(&mut Project, EditorCommand) -> Result<DocumentChange, CommandError>,
    ) -> Result<DocumentChange, CommandError> {
        let mut shown = self.base.clone();
        let change = apply(&mut shown, command.clone())?;
        self.preview = Some((command, change.clone()));
        Ok(if self.show(shown) {
            change
        } else {
            DocumentChange::Unchanged
        })
    }

    /// Предпросмотра на экране больше нет: документ снова такой, каким был до него.
    pub(crate) fn preview_nothing(&mut self) {
        self.preview = None;
        self.show(self.base.clone());
    }

    fn show(&mut self, shown: Project) -> bool {
        let is_other = shown != self.shown;
        if is_other {
            self.shown = shown;
            self.has_moved = true;
        }
        is_other
    }

    /// Повторяет последний кадр предпросмотра поверх основы.
    fn show_over_base(
        &mut self,
        apply: &impl Fn(&mut Project, EditorCommand) -> Result<DocumentChange, CommandError>,
    ) {
        self.shown = self.base.clone();
        // Правка могла убрать то, что тянет рука: показывать тогда больше нечего.
        if let Some((command, _)) = self.preview.take()
            && let Ok(change) = apply(&mut self.shown, command.clone())
        {
            self.preview = Some((command, change));
        }
    }

    // Запоминаем изменение, которое жест внёс в документ.
    fn note(&mut self, change: &DocumentChange) {
        // Одинаковые изменения не повторяются: сотня кадров перетаскивания затрагивает
        // один и тот же объект и описывается одной записью, а не сотней.
        if !self.changes.contains(change) {
            // Новое для жеста изменение попадает в описание.
            self.changes.push(change.clone());
        }
    }

    /// Кладёт жест на другой подтверждённый документ.
    ///
    /// Шаг, которому больше не за что взяться (чужая правка убрала клип), пропускается: остаток жеста
    /// от этого не страдает.
    pub(crate) fn replay_on(
        &mut self,
        confirmed: &Project,
        apply: &impl Fn(&mut Project, EditorCommand) -> Result<DocumentChange, CommandError>,
    ) {
        self.base = confirmed.clone();
        self.changes.clear();
        for step in std::mem::take(&mut self.steps) {
            if let Ok(change) = apply(&mut self.base, step.clone()) {
                self.note(&change);
                self.steps.push(step);
            }
        }
        self.show_over_base(apply);
    }

    /// Приводит в порядок производное обоих снимков: услышали новое или правка сменила ведущую ручку.
    pub(crate) fn tie_together(&mut self, knowledge: &Knowledge) {
        self.base.tie_together(knowledge);
        self.shown.tie_together(knowledge);
    }

    // Описание всего жеста для единственной записи истории.
    pub(crate) fn take_description(self) -> DocumentChange {
        // Схлопываем накопленные изменения: пустой жест остаётся no-op.
        let mut changes = self.changes;
        changes.extend(self.preview.map(|(_, change)| change));
        DocumentChange::group(changes)
    }
}

// Итог завершения жеста для интерфейса.
#[derive(Debug, Clone, PartialEq)]
pub enum GestureOutcome {
    // Жест подтверждён и стал одной записью истории.
    Committed(CommandOutcome),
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
