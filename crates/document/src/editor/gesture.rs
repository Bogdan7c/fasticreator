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
//! Escape возвращает только то, что делала рука. Не лёг хоть один шаг — жест снят целиком: половина сделанного рукой
//! никому не нужна. Рука при этом ещё держит, поэтому снятый жест остаётся открытым и на всё отвечает причиной.
//!
//! Номера созданного сразу за жестом. По ним его зовут следующие правки той же руки, поэтому ни повтор, ни чужая правка
//! этих номеров не переназначают.
//!
//! У каждого автора жест свой, и предпросмотра чужих он не видит. Чужая правка и чужая отмена пересчитывают его целиком, и
//! метка [`GestureStamp`] становится другой: подтвердить можно только то, что клиент видел.
//!
//! Удаление объекта во время жеста подчиняется тому же правилу: удаление входит в жест,
//! поэтому Escape возвращает и его тоже. Если объект исчез, следующие обновления жеста
//! получают обычную причину отказа («клипа больше нет»), и интерфейс показывает её.

use crate::model::{
    ids::Numbers,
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
    /// Каким по счёту жестом документа он открыт.
    number: u64,
    /// Сколько раз менялось то, что под рукой видно.
    frame: u64,
    /// Монтаж, вид и формат, в которых ведут рукой: с места на место жест не переходит.
    place: Place,
    // Изменения жеста: из них собирается описание единственной записи истории.
    changes: Vec<DocumentChange>,
    /// Правки руки по порядку: по ним жест повторяется поверх чужой правки.
    steps: Vec<Step>,
    /// Подтверждённый документ с шагами руки. От него считается каждый кадр предпросмотра.
    base: Project,
    /// Последний кадр предпросмотра: команда и то, что она изменила в документе.
    preview: Option<(EditorCommand, DocumentChange)>,
    /// Номера кадров предпросмотра: все они зовут созданное одинаково.
    preview_numbers: Numbers,
    /// То, что видно: `base` вместе с кадром предпросмотра.
    shown: Project,
    /// Менялось ли на экране хоть что-нибудь. Клип, который увели и вернули, на экране менялся.
    has_moved: bool,
    /// Почему жест снят. Пока рука не отпустила, причину получает каждая её правка.
    lost: Option<CommandError>,
}

#[derive(Debug, Clone)]
struct Step {
    command: EditorCommand,
    /// Под какими номерами стоит созданное этим шагом.
    numbers: Numbers,
}

// Реализация открытого жеста: накопление изменений и итог.
impl OpenGesture {
    /// Жест начинается без единого изменения: его может и не случиться.
    pub(crate) fn begin(place: Place, confirmed: &Project, number: u64) -> Self {
        Self {
            number,
            frame: 0,
            place,
            changes: Vec::new(),
            steps: Vec::new(),
            base: confirmed.clone(),
            preview: None,
            preview_numbers: Numbers::default(),
            shown: confirmed.clone(),
            has_moved: false,
            lost: None,
        }
    }

    pub(crate) const fn stamp(&self) -> GestureStamp {
        GestureStamp {
            gesture: self.number,
            frame: self.frame,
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

    pub(crate) const fn lost(&self) -> Option<&CommandError> {
        self.lost.as_ref()
    }

    /// Номера, которые жест держит. Когда он закончился ничем, их возвращают.
    pub(crate) fn into_numbers(self) -> Numbers {
        let mut held = self.preview_numbers;
        for step in self.steps {
            held.add(step.numbers);
        }
        held
    }

    /// Правка той же руки. Она входит в основу, а кадр предпросмотра ложится поверх: без этого её стёр бы следующий кадр,
    /// а неподвижная мышь потеряла бы сам перенос.
    pub(crate) fn step(
        &mut self,
        command: EditorCommand,
        apply: &impl Fn(&mut Project, EditorCommand) -> Result<DocumentChange, CommandError>,
    ) -> Result<DocumentChange, CommandError> {
        self.check()?;
        let command = command.pointing_at_changes(&self.base);
        let mut numbers = Numbers::default();
        let (base, change) = perform(&self.base, &command, &mut numbers, apply)?;
        if !change.is_unchanged() {
            self.base = base;
            self.note(&change);
            self.steps.push(Step { command, numbers });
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
        self.check()?;
        let command = command.pointing_at_changes(&self.base);
        let (shown, change) = perform(&self.base, &command, &mut self.preview_numbers, apply)?;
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

    fn check(&self) -> Result<(), CommandError> {
        self.lost.clone().map_or(Ok(()), Err)
    }

    fn show(&mut self, shown: Project) -> bool {
        let is_other = shown != self.shown;
        if is_other {
            self.put_on_screen(shown);
            self.has_moved = true;
        }
        is_other
    }

    fn put_on_screen(&mut self, shown: Project) {
        if shown != self.shown {
            self.frame += 1;
        }
        self.shown = shown;
    }

    /// Повторяет последний кадр предпросмотра поверх основы.
    fn show_over_base(
        &mut self,
        apply: &impl Fn(&mut Project, EditorCommand) -> Result<DocumentChange, CommandError>,
    ) {
        // Правка той же руки могла убрать то, что тянут: показывать тогда больше нечего.
        if self.repeat_preview(apply).is_err() {
            self.preview = None;
            self.put_on_screen(self.base.clone());
        }
    }

    fn repeat_preview(
        &mut self,
        apply: &impl Fn(&mut Project, EditorCommand) -> Result<DocumentChange, CommandError>,
    ) -> Result<(), CommandError> {
        let Some((command, told)) = &mut self.preview else {
            self.put_on_screen(self.base.clone());
            return Ok(());
        };
        let (shown, change) = perform(&self.base, command, &mut self.preview_numbers, apply)?;
        *told = change;
        self.put_on_screen(shown);
        Ok(())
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

    /// Кладёт жест на другой подтверждённый документ. Не лёг — он снят, и видно документ без него.
    pub(crate) fn replay_on(
        &mut self,
        confirmed: &Project,
        apply: &impl Fn(&mut Project, EditorCommand) -> Result<DocumentChange, CommandError>,
    ) {
        self.base = confirmed.clone();
        if self.lost.is_none() {
            self.lost = self.repeat(apply).err();
        }
        if self.lost.is_some() {
            self.preview = None;
            self.base = confirmed.clone();
            self.put_on_screen(confirmed.clone());
        }
    }

    fn repeat(
        &mut self,
        apply: &impl Fn(&mut Project, EditorCommand) -> Result<DocumentChange, CommandError>,
    ) -> Result<(), CommandError> {
        self.changes.clear();
        for at in 0..self.steps.len() {
            let Step { command, numbers } = &mut self.steps[at];
            let (base, change) = perform(&self.base, command, numbers, apply)?;
            self.base = base;
            self.note(&change);
        }
        self.repeat_preview(apply)
    }

    // Описание всего жеста для единственной записи истории.
    pub(crate) fn take_description(self) -> DocumentChange {
        // Схлопываем накопленные изменения: пустой жест остаётся no-op.
        let mut changes = self.changes;
        changes.extend(self.preview.map(|(_, change)| change));
        DocumentChange::group(changes)
    }
}

impl EditorCommand {
    /// Эта же правка, но называет она только то, что меняет. Вид клипа целиком при повторе поверх чужой правки вернул бы
    /// всё, что поменял другой: непрозрачность тянут, а поворот вдруг прежний.
    fn pointing_at_changes(self, seen: &Project) -> Self {
        match self {
            Self::SetClipStyle { clip, style } => match seen.clip(clip) {
                Some(known) => Self::EditClipStyle {
                    clip,
                    edits: style.edits_since(known.style()),
                },
                None => Self::SetClipStyle { clip, style },
            },
            Self::Group(parts) => {
                let parts = parts.into_iter();
                Self::Group(parts.map(|part| part.pointing_at_changes(seen)).collect())
            }
            other => other,
        }
    }
}

/// Какой жест и какой его кадр. По метке клиент подтверждает именно то, что видел.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GestureStamp {
    pub gesture: u64,
    pub frame: u64,
}

/// Почему увиденное не подтвердить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StampError {
    /// Этого жеста уже нет.
    Closed,
    /// Чужая правка его пересчитала, и под рукой теперь другое. Метка — от нового кадра.
    Recounted(GestureStamp),
}

/// Выполняет правку руки поверх `ground`. В `own` лежат номера, под которыми она уже создавала: им она и следует, а новые
/// закрепляет за жестом.
fn perform(
    ground: &Project,
    command: &EditorCommand,
    own: &mut Numbers,
    apply: &impl Fn(&mut Project, EditorCommand) -> Result<DocumentChange, CommandError>,
) -> Result<(Project, DocumentChange), CommandError> {
    loop {
        let mut document = ground.clone();
        document.number_again(own);
        let change = apply(&mut document, command.clone())?;
        // Отказ значит, что новые номера в этот миг заняла соседняя правка.
        if let Ok(issued) = document.hold_numbers() {
            own.add(issued);
            return Ok((document, change));
        }
    }
}

// Итог завершения жеста для интерфейса.
#[derive(Debug, Clone, PartialEq)]
pub enum GestureOutcome {
    // Жест подтверждён и стал одной записью истории.
    Committed(CommandOutcome),
    /// Жест в документ не лёг: чужая правка убрала то, что он правил, или вместе с ним документ стал бы неверным. Чужое
    /// остаётся, а от жеста в документе ничего нет.
    Lost(CommandError),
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
