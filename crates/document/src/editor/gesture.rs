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

use super::basis::Basis;
use super::batch::{Batch, Order};
use crate::model::{
    ids::Numbers,
    project::{Place, Project},
};
// Импортируем описание изменения документа.
use super::command::EditorCommand;
use super::error::CommandError;
use super::outcome::{CommandOutcome, DocumentChange, DocumentRevision};
use super::rebase::{Hand, Seen};
use std::{ops::Range, sync::Arc};

/// Открытый жест: где он начат, что рука уже сделала и как от этого выглядит документ.
///
/// Подтверждённый документ жест не трогает. То, что видно под рукой, — отдельный снимок поверх него.
///
/// Копия стоит нескольких указателей, сколько бы команд рука ни прислала: снимают её под замком.
#[derive(Debug, Clone)]
pub struct OpenGesture {
    /// Каким по счёту жестом документа он открыт.
    number: u64,
    /// Сколько раз менялось то, что под рукой видно.
    frame: u64,
    /// Сколько раз жест вообще двигали. Копию, которую двигали в стороне, кладут обратно, только если его с тех пор не
    /// трогали.
    moves: u64,
    /// На какой версии документа он лежит.
    laid_on: DocumentRevision,
    /// Монтаж, вид и формат, в которых ведут рукой: с места на место жест не переходит.
    place: Place,
    // Изменения жеста: из них собирается описание единственной записи истории.
    changes: Arc<Vec<DocumentChange>>,
    /// Правки руки по порядку: по ним жест повторяется поверх чужой правки.
    steps: Arc<Vec<Step>>,
    /// Подтверждённый документ с шагами руки. От него считается каждый кадр предпросмотра.
    base: Project,
    /// Какой основу видел автор, когда сам в последний раз что-то в неё добавил. Чужое сюда не входит.
    at_start: Project,
    /// Последний кадр предпросмотра.
    preview: Option<Arc<Preview>>,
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
struct Preview {
    deed: Deed,
    /// Что команды изменили в документе.
    change: DocumentChange,
}

#[derive(Debug, Clone)]
struct Step {
    deed: Deed,
    /// Под какими номерами стоит созданное этим шагом.
    numbers: Numbers,
}

/// Что рука сделала за раз: команды по порядку и то, каким документ был у неё перед глазами. Окно шлёт одну команду, чужой
/// клиент — пакет.
#[derive(Debug, Clone)]
struct Deed {
    commands: Arc<[EditorCommand]>,
    seen: Seen,
}

// Реализация открытого жеста: накопление изменений и итог.
impl OpenGesture {
    /// Жест начинается без единого изменения: его может и не случиться.
    pub(crate) fn begin(
        place: Place,
        (confirmed, revision): (&Project, DocumentRevision),
        number: u64,
    ) -> Self {
        Self {
            number,
            frame: 0,
            moves: 0,
            laid_on: revision,
            place,
            changes: Arc::default(),
            steps: Arc::default(),
            base: confirmed.clone(),
            at_start: confirmed.clone(),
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

    /// Тот ли это жест и ничего ли с ним не случилось с тех пор, как у него было столько движений.
    pub(super) const fn is_still(&self, copy: &Self, moves: u64) -> bool {
        self.number == copy.number && self.moves == moves
    }

    pub(super) const fn moves(&self) -> u64 {
        self.moves
    }

    pub(super) const fn laid_on(&self) -> DocumentRevision {
        self.laid_on
    }

    /// Номера всего, что жест создал и держит за собой.
    pub(super) fn numbers(&self) -> Vec<Range<u64>> {
        let steps = self.steps.iter().map(|step| &step.numbers);
        let held = steps.chain([&self.preview_numbers]);
        held.flat_map(Numbers::runs).collect()
    }

    /// Команды жеста по порядку, какими они ложатся на его основу.
    pub(super) fn commands(&self) -> impl Iterator<Item = &EditorCommand> {
        let steps = self.steps.iter().map(|step| &step.deed);
        let deeds = steps.chain(self.preview.iter().map(|preview| &preview.deed));
        deeds.flat_map(|deed| &*deed.commands)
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
    pub(crate) fn held_numbers(&self) -> Numbers {
        let mut held = self.preview_numbers.clone();
        for step in &*self.steps {
            held.add(step.numbers.clone());
        }
        held
    }

    /// Правка той же руки. Она входит в основу, а кадр предпросмотра ложится поверх: без этого её стёр бы следующий кадр,
    /// а неподвижная мышь потеряла бы сам перенос.
    pub(crate) fn step(
        &mut self,
        command: EditorCommand,
        hand: Hand<'_>,
    ) -> Result<DocumentChange, CommandError> {
        self.check()?;
        self.moves += 1;
        let deed = Deed {
            commands: Arc::new([command]),
            seen: self.seen(),
        };
        let mut numbers = Numbers::default();
        let (base, change) = repeat(&self.base, &deed, &mut numbers, hand)?;
        if !change.is_unchanged() {
            self.base = base;
            self.at_start = self.base.clone();
            self.note(&change);
            Arc::make_mut(&mut self.steps).push(Step { deed, numbers });
            self.has_moved = true;
        }
        self.show_over_base(hand);
        Ok(change)
    }

    /// Новый кадр предпросмотра заменяет прошлый, а не добавляется к нему. Отвечает, изменилось ли то, что видно.
    pub(crate) fn preview(
        &mut self,
        command: EditorCommand,
        hand: Hand<'_>,
    ) -> Result<DocumentChange, CommandError> {
        self.check()?;
        let deed = Deed {
            commands: Arc::new([command]),
            seen: self.seen(),
        };
        let (shown, change) = repeat(&self.base, &deed, &mut self.preview_numbers, hand)?;
        Ok(self.show_deed(deed, shown, change))
    }

    /// То же для пакета: `commands` собирает следующую команду по тому, что создали прошлые, и рассказывает о нём по-своему.
    pub(super) fn preview_batch<T, E: From<CommandError>>(
        &mut self,
        commands: impl Fn(&mut Batch) -> Result<T, E>,
        hand: Hand<'_>,
    ) -> Result<(DocumentChange, T), E> {
        self.check()?;
        let done = perform(&self.base, &mut self.preview_numbers, hand, |batch| {
            batch.keep_commands();
            let told = commands(batch)?;
            Ok::<_, E>((batch.give_commands(), told))
        });
        let (shown, change, (commands, told)) = done?;
        let deed = Deed {
            commands: commands.into(),
            seen: self.seen(),
        };
        Ok((self.show_deed(deed, shown, change), told))
    }

    fn show_deed(&mut self, deed: Deed, shown: Project, change: DocumentChange) -> DocumentChange {
        self.moves += 1;
        self.preview = Some(Arc::new(Preview {
            deed,
            change: change.clone(),
        }));
        if self.show(shown) {
            change
        } else {
            DocumentChange::Unchanged
        }
    }

    /// Предпросмотра на экране больше нет: документ снова такой, каким был до него.
    pub(crate) fn preview_nothing(&mut self) {
        self.moves += 1;
        self.preview = None;
        self.show(self.base.clone());
    }

    /// По чему автор составил команду, которую прислал сейчас.
    fn seen(&self) -> Seen {
        Seen {
            at_start: self.at_start.clone(),
            lately: self.base.clone(),
        }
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
    fn show_over_base(&mut self, hand: Hand<'_>) {
        // Правка той же руки могла убрать то, что тянут: показывать тогда больше нечего.
        if self.repeat_preview(hand).is_err() {
            self.preview = None;
            self.put_on_screen(self.base.clone());
        }
    }

    fn repeat_preview(&mut self, hand: Hand<'_>) -> Result<(), CommandError> {
        let Some(preview) = &mut self.preview else {
            self.put_on_screen(self.base.clone());
            return Ok(());
        };
        let (shown, change) = repeat(&self.base, &preview.deed, &mut self.preview_numbers, hand)?;
        Arc::make_mut(preview).change = change;
        self.put_on_screen(shown);
        Ok(())
    }

    // Запоминаем изменение, которое жест внёс в документ.
    fn note(&mut self, change: &DocumentChange) {
        // Одинаковые изменения не повторяются: сотня кадров перетаскивания затрагивает
        // один и тот же объект и описывается одной записью, а не сотней.
        if !self.changes.contains(change) {
            // Новое для жеста изменение попадает в описание.
            Arc::make_mut(&mut self.changes).push(change.clone());
        }
    }

    /// Кладёт жест на документ, который выпустил другой автор. Это всегда новый кадр. Если на экране всё осталось как было,
    /// рука накрыла чужую правку целиком, и подтвердить такое не глядя нельзя.
    pub(super) fn replay_on_foreign(
        &mut self,
        confirmed: (&Project, DocumentRevision),
        hand: Hand<'_>,
    ) {
        let seen = self.frame;
        self.replay_on(confirmed, hand);
        if self.frame == seen {
            self.frame += 1;
        }
    }

    /// Кладёт жест на другой подтверждённый документ. Не лёг — он снят, и видно документ без него.
    pub(crate) fn replay_on(
        &mut self,
        (confirmed, revision): (&Project, DocumentRevision),
        hand: Hand<'_>,
    ) {
        self.moves += 1;
        self.laid_on = revision;
        self.base = confirmed.clone();
        if self.lost.is_none() {
            self.lost = self.repeat(hand).err();
        }
        if self.lost.is_some() {
            self.preview = None;
            self.base = confirmed.clone();
            self.put_on_screen(confirmed.clone());
        }
    }

    fn repeat(&mut self, hand: Hand<'_>) -> Result<(), CommandError> {
        self.changes = Arc::default();
        for at in 0..self.steps.len() {
            let Step { deed, numbers } = &mut Arc::make_mut(&mut self.steps)[at];
            let (base, change) = repeat(&self.base, deed, numbers, hand)?;
            self.base = base;
            self.note(&change);
        }
        self.repeat_preview(hand)
    }

    // Описание всего жеста для единственной записи истории.
    pub(crate) fn take_description(self) -> DocumentChange {
        // Схлопываем накопленные изменения: пустой жест остаётся no-op.
        let mut changes = Arc::unwrap_or_clone(self.changes);
        changes.extend(self.preview.map(|preview| preview.change.clone()));
        DocumentChange::group(changes)
    }
}

/// Какой жест и какой его кадр. По метке клиент подтверждает именно то, что видел: и свою картинку, и чужой документ под ней.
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

/// Повторяет сделанное рукой поверх `ground`. Нетронутого рукой команды при этом не меняют ([`Hand::laid_on`]).
fn repeat(
    ground: &Project,
    deed: &Deed,
    own: &mut Numbers,
    hand: Hand<'_>,
) -> Result<(Project, DocumentChange), CommandError> {
    let laid_on = |command| hand.laid_on(command, &deed.seen, ground);
    let commands: Vec<EditorCommand> = deed.commands.iter().map(laid_on).collect();
    let done = perform(ground, own, hand, |batch| {
        for command in &commands {
            batch.take(command.clone())?;
        }
        Ok::<_, CommandError>(())
    });
    done.map(|(document, change, ())| (document, change))
}

/// Выполняет команды под рукой поверх `ground`. Порядок после себя они не наводят: это сделает подтверждение.
///
/// В `own` лежат номера, под которыми рука уже создавала: им команды и следуют, а новые закрепляются за жестом.
fn perform<T, E: From<CommandError>>(
    ground: &Project,
    own: &mut Numbers,
    hand: Hand<'_>,
    commands: impl Fn(&mut Batch) -> Result<T, E>,
) -> Result<(Project, DocumentChange, T), E> {
    loop {
        let mut numbered = ground.clone();
        numbered.number_again(own);
        let mut batch = Batch::over(&numbered, hand.place, Basis::AsShown(hand.knowledge))?;
        let told = commands(&mut batch)?;
        let mut edited = batch.finish(Order::LeftForLater)?;
        // Отказ значит, что новые номера в этот миг заняла соседняя правка.
        if let Ok(issued) = edited.document.hold_numbers() {
            own.add(issued);
            return Ok((edited.document, edited.change, told));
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
