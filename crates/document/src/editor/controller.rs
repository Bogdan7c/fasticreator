//! Владелец документа: единственная точка монтажных изменений.
//!
//! Контроллер держит `Project`, применяет команды и ведёт историю правок. Он не знает,
//! кто их отправил: кнопка, shortcut или контекстное меню идут одним путём и получают один результат.
//! Декодер, превью и медиасервисы сюда не входят: контроллер документа не владеет воспроизведением,
//! поэтому Undo и Redo не обращаются ни к какому медиасервису — они работают со снимками документа.
//!
//! Три величины не смешиваются:
//! - ревизия [`DocumentRevision`] говорит, актуален ли чужой расчёт (превью, будущий анализ);
//! - история [`History`] хранит состояния документа для Undo и Redo;
//! - контрольная точка [`SavePoint`] говорит, отличается ли документ от сохранённого.

// Импортируем системное время: время сохранения приходит от успешной записи файла.
use crate::model::knowledge::{Knowledge, KnownProject};
use std::time::SystemTime;

use property::Id;

// Импортируем типы документа, которые нужны применению команд.
use crate::model::identity::{IdentitySource, ProjectId, ProjectIdentity};
use crate::model::project::{
    CompoundOpError, EditOutcome, Project, SequenceId, TrackCleanup, Viewpoint,
};

use super::applying::apply_one;
// Импортируем типизированные команды монтажа.
use super::command::EditorCommand;
// Импортируем причины отказа команд.
use super::error::CommandError;
// Импортируем жест пользователя: открытый жест и его итоги.
use super::gesture::{GestureError, GestureOutcome, OpenGesture};
// Импортируем историю правок: снимки состояний и границу памяти.
use super::history::{
    History, HistoryError, HistoryLimits, HistoryOutcome, HistorySize, HistorySnapshot,
};
// Импортируем описание изменения документа.
use super::outcome::DocumentChange;
use super::publish::apply_confirmed;
// Импортируем контрольную точку сохранения и её состояние для интерфейса.
use super::savepoint::{DocumentOrigin, SaveBegin, SavePoint, SaveState, SaveTarget, SaveTicket};
// Импортируем результат команды и ревизию через реэкспорт модуля.
use super::{CommandOutcome, DocumentRevision};

// Владелец документа проекта: хранит его, применяет команды и ведёт историю правок.
#[derive(Debug)]
pub struct EditorController {
    // Единственный документ, который контроллер меняет командами.
    document: Project,
    /// Документ, каким его видно, пока правят не первый вид графики. `None` — таким же.
    seen: Option<Project>,
    /// То же для основы жеста.
    base_seen: Option<Project>,
    // Ревизия документа: растёт только на настоящем изменении и никогда не откатывается назад.
    revision: DocumentRevision,
    // История правок: состояния документа для Undo и Redo.
    history: History,
    // Открытый жест пользователя: пока он есть, история ждёт подтверждения.
    gesture: Option<OpenGesture>,
    /// Идёт набор текста: следующая буква продолжает последнюю запись истории.
    typing: bool,
    // Контрольная точка сохранения: с ней сравнивается документ для признака dirty.
    savepoint: SavePoint,
    /// Посчитанное о документе. Лежит рядом с ним, а не внутри: ни правкой, ни поводом сохраниться не становится.
    ///
    /// Контроллер правит то, что видит человек, поэтому берёт ответы как [`Basis::AsShown`](super::Basis::AsShown):
    /// пока расчёт не дошёл до этого кадра, годится прошлый ответ. Остальным клиентам прошлый не годится.
    knowledge: Knowledge,
    /// Откуда берутся личности проектов. `None` — называть их некому: так у сценария и у проверок.
    identities: Option<Box<dyn IdentitySource>>,
}

// Реализация владельца документа.
impl EditorController {
    // Открываем контроллер над готовым документом: документ приходит из набора или файла проекта.
    pub fn new(document: Project) -> Self {
        Self::with_history(document, HistoryLimits::default())
    }

    /// То же с историей другой длины. Пределы остаются и у следующих открытых проектов.
    pub fn with_history(mut document: Project, limits: HistoryLimits) -> Self {
        document.adopt_numbers();
        // История и контрольная точка начинаются от одного и того же состояния документа.
        let mut controller = Self {
            // Документ открывается на первой записи истории.
            history: History::new(&document, limits),
            // Точка сохранения берёт эталоном загруженный документ.
            savepoint: SavePoint::new(&document),
            // Документ проекта.
            document,
            seen: None,
            base_seen: None,
            // До первой команды документ стоит на начальной ревизии.
            revision: DocumentRevision::INITIAL,
            // Жеста на старте нет.
            gesture: None,
            typing: false,
            knowledge: Knowledge::default(),
            identities: None,
        };
        controller.settle();
        controller
    }

    /// То же, но каждый проект отсюда получает личность: открытый сейчас, новый, прочитанный без неё и независимая копия.
    #[must_use]
    pub fn naming_projects(mut self, identities: Box<dyn IdentitySource>) -> Self {
        self.identities = Some(identities);
        let identity = self
            .identity()
            .or_else(|| self.fresh_identity().map(ProjectIdentity::new));
        self.savepoint.set_identity(identity);
        self
    }

    // Отдаём документ только для чтения: изменяемого доступа наружу у контроллера нет.
    //
    // Если открыт не первый вид графики, это документ в этом виде: его видят и плеер, и инспектор.
    pub fn document(&self) -> &Project {
        // Возвращаем документ без копирования и без права на правку.
        self.seen.as_ref().unwrap_or(&self.document)
    }

    /// Что сейчас посчитано о документе: с этим набором его и читают.
    pub const fn knowledge(&self) -> &Knowledge {
        &self.knowledge
    }

    /// Документ вместе с посчитанным о нём: так его показывают.
    pub fn known(&self) -> KnownProject<'_> {
        KnownProject::new(self.document(), &self.knowledge)
    }

    /// Принимает новые ответы служб. Документ, его версия, история и признак сохранности остаются прежними, а картинка
    /// от ответов меняется.
    pub fn learn(&mut self, knowledge: Knowledge) {
        let is_same_sound = self.knowledge.heard() == knowledge.heard();
        self.knowledge = knowledge;
        if !is_same_sound {
            self.settle();
        }
    }

    /// Доводит документ до порядка после любой его перемены: снимок истории и основа жеста помнят
    /// только то, что было услышано к их времени.
    fn settle(&mut self) {
        self.document.tie_together(&self.knowledge);
        self.seen = self.document.seen(&self.knowledge);
    }

    // Отдаём текущую ревизию документа: по ней медиасервис проверяет актуальность ответов (шаг 05).
    pub const fn revision(&self) -> DocumentRevision {
        // Возвращаем ревизию, на которой стоит документ.
        self.revision
    }

    pub fn finish_typing(&mut self) {
        self.typing = false;
    }

    // Применяем команду к документу и описываем произошедшее.
    // Отказ не оставляет частичных изменений: документ либо меняется целиком, либо не меняется.
    // Пока открыт жест, команда входит в этот жест и отдельной записи истории не создаёт.
    pub fn apply(&mut self, command: EditorCommand) -> Result<CommandOutcome, CommandError> {
        let step = self.gesture.is_some().then(|| command.clone());
        // Применяем команду к единственному документу владельца.
        let change = match &mut self.gesture {
            Some(gesture) if gesture.base().is_some() => {
                let change = Self::apply_under_preview(
                    &mut self.document,
                    gesture,
                    command,
                    &self.knowledge,
                )?;
                self.base_seen = gesture.base().and_then(|base| base.seen(&self.knowledge));
                change
            }
            Some(_) => apply_one(&mut self.document, command, &self.knowledge)?,
            None => apply_confirmed(&mut self.document, command, &self.knowledge)?,
        };
        if let (Some(gesture), Some(step)) = (&mut self.gesture, step)
            && !change.is_unchanged()
        {
            gesture.remember_step(step);
        }
        // Дополняем изменение ревизией и учётом в истории.
        Ok(self.finish(change))
    }

    /// Применяет правку, которую делает не рука, держащая жест: файл разобрался, служба ответила.
    ///
    /// Правка сразу становится своей записью истории, а жест повторяется поверх неё. Поэтому Escape её не
    /// стирает, а Undo отменяет отдельно. Без жеста это обычная команда.
    pub fn apply_beside_gesture(
        &mut self,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let Some(mut gesture) = self.gesture.take() else {
            return self.apply(command);
        };
        let hand_moved = gesture.changed_since(self.revision);
        let place = self.document.viewpoint();
        let before_command = std::mem::replace(&mut self.document, self.history.current().clone());
        self.keep_open(place);
        self.settle();
        let applied = apply_confirmed(&mut self.document, command, &self.knowledge);
        let change = match applied {
            Ok(change) if !change.is_unchanged() => change,
            // Документа правка не коснулась: жест продолжается, будто её не было.
            nothing_done => {
                self.document = before_command;
                self.settle();
                self.gesture = Some(gesture);
                return nothing_done.map(|change| CommandOutcome::new(self.revision, change));
            }
        };
        // Жеста у контроллера сейчас нет, поэтому правка попадает в историю обычным порядком.
        self.typing = false;
        let outcome = self.finish(change);
        self.replay(&mut gesture);
        self.settle();
        self.base_seen = gesture.base().and_then(|base| base.seen(&self.knowledge));
        if !hand_moved {
            gesture.restart_at(self.revision);
        }
        self.gesture = Some(gesture);
        self.savepoint.refresh(&self.document);
        Ok(outcome)
    }

    /// Кладёт жест поверх подтверждённого документа.
    fn replay(&mut self, gesture: &mut OpenGesture) {
        self.document = gesture.replay_on(&self.document, |document, command| {
            apply_one(document, command, &self.knowledge).ok()
        });
    }

    /// Последнее подтверждённое состояние: без вещи, которую ещё тянут, и без непринятой обрезки. Виды
    /// графики лежат в нём отдельно от содержимого, как и в файле.
    ///
    /// Его пишут в файл и отдают экспорту.
    pub fn confirmed_document(&self) -> &Project {
        confirmed_of(self.gesture.as_ref(), &self.history, &self.document)
    }

    /// Правка посреди перетаскивания входит в основу, а текущий кадр ложится поверх неё.
    ///
    /// Без этого правку стёр бы следующий кадр, а неподвижная мышь потеряла бы сам перенос.
    /// Доделывает правку, результат которой пришёл позже неё: титр бросили на лицо, а путь лица нашёлся через несколько
    /// секунд. Если с ревизии `since` документ никто не трогал, отмена вернёт сразу к началу той правки. Иначе это
    /// обычная новая правка: чужое вместе с ней не отменяется.
    pub fn complete(
        &mut self,
        since: DocumentRevision,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        if self.revision != since || self.gesture.is_some() {
            return self.apply(command);
        }
        let change = apply_confirmed(&mut self.document, command, &self.knowledge)?;
        if change.is_unchanged() {
            return Ok(CommandOutcome::new(self.revision, change));
        }
        self.settle();
        self.revision = self.revision.advanced();
        self.typing = false;
        if !self.history.amend(&self.document) {
            self.history.record(&self.document, change.clone());
        }
        self.savepoint.refresh(&self.document);
        Ok(CommandOutcome::new(self.revision, change))
    }

    fn apply_under_preview(
        document: &mut Project,
        gesture: &mut OpenGesture,
        command: EditorCommand,
        knowledge: &Knowledge,
    ) -> Result<DocumentChange, CommandError> {
        let shown = gesture.shown_command().cloned();
        let Some(base) = gesture.base_mut() else {
            return apply_one(document, command, knowledge);
        };
        let change = apply_one(base, command, knowledge)?;
        *document = base.clone();
        if let Some(shown) = shown {
            match apply_one(document, shown.clone(), knowledge) {
                Ok(change) => gesture.show(shown, change),
                // Правка убрала то, что тянет рука: показывать больше нечего.
                Err(_) => gesture.show_nothing(),
            }
        }
        Ok(change)
    }

    /// Показывает жест: документ на момент нажатия плюс эта команда.
    ///
    /// Прошлый кадр того же жеста забывается целиком. Вне жеста это обычная команда.
    pub fn preview(&mut self, command: EditorCommand) -> Result<CommandOutcome, CommandError> {
        let Some(gesture) = self.gesture.as_mut() else {
            return self.apply(command);
        };
        if gesture.base().is_none() {
            self.base_seen.clone_from(&self.seen);
        }
        let mut shown = gesture.base_or_remember(&self.document).clone();
        let change = apply_one(&mut shown, command.clone(), &self.knowledge)?;
        gesture.show(command, change.clone());
        if !self.replace_shown(shown) {
            return Ok(CommandOutcome::new(
                self.revision,
                DocumentChange::Unchanged,
            ));
        }
        Ok(CommandOutcome::new(self.revision, change))
    }

    /// Под рукой некуда встать: монтаж показан таким, каким был до жеста.
    pub fn preview_nothing(&mut self) {
        let Some(gesture) = &mut self.gesture else {
            return;
        };
        gesture.show_nothing();
        if let Some(base) = gesture.base().cloned() {
            self.replace_shown(base);
        }
    }

    /// Меняет документ на экране и говорит, отличался ли он.
    fn replace_shown(&mut self, shown: Project) -> bool {
        if shown == self.document {
            return false;
        }
        self.document = shown;
        self.settle();
        self.revision = self.revision.advanced();
        self.savepoint.refresh(&self.document);
        true
    }

    /// Документ, от которого считается перетаскивание: предпросмотр в него не входит.
    pub fn document_before_preview(&self) -> &Project {
        let base = self.gesture.as_ref().and_then(OpenGesture::base);
        base.map_or_else(
            || self.document(),
            |base| self.base_seen.as_ref().unwrap_or(base),
        )
    }

    // Завершаем команду: ревизия и история меняются только тогда, когда документ действительно изменился.
    fn finish(&mut self, change: DocumentChange) -> CommandOutcome {
        // No-op не двигает ревизию и не оставляет записи: иначе превью и история обманывались бы.
        if change.is_unchanged() {
            // Возвращаем документ на прежней ревизии с описанием «ничего не изменилось».
            return CommandOutcome::new(self.revision, change);
        }
        self.settle();
        // Документ изменился: переходим на следующую ревизию.
        self.revision = self.revision.advanced();
        // Разбираем, куда попадёт изменение: в открытый жест или в отдельную запись истории.
        if let Some(gesture) = self.gesture.as_mut() {
            // Пока жест открыт, изменение становится частью его предпросмотра.
            // Дорожки не исчезают под рукой: уборка ждёт конца жеста.
            gesture.note(&change);
        } else {
            self.document
                .keep_centered(self.history.current(), &self.knowledge);
            self.document.remove_emptied_tracks(self.history.current());
            // Без жеста каждое изменение — своя запись истории, и только буквы складываются.
            let continues = self.typing && change.is_typing();
            if continues {
                self.history.extend(&self.document, change.clone());
            } else {
                self.history.record(&self.document, change.clone());
            }
            self.typing = change.is_typing();
        }
        // Пересчитываем признак несохранённых изменений от нового содержимого документа.
        self.savepoint.refresh(&self.document);
        // Возвращаем результат вместе с актуальной ревизией.
        CommandOutcome::new(self.revision, change)
    }

    // Открываем жест: документ меняется живым предпросмотром, история ждёт подтверждения.
    pub fn begin_gesture(&mut self) -> Result<(), GestureError> {
        // Второй жест перепутал бы записи истории, поэтому вложенные жесты запрещены.
        if self.gesture.is_some() {
            // Называем причину отказа вместо тихого подлога жеста.
            return Err(GestureError::AlreadyOpen);
        }
        // Запоминаем жест вместе с ревизией, на которой он начался.
        self.gesture = Some(OpenGesture::begin(self.revision));
        // Начало жеста само по себе документ не меняет.
        Ok(())
    }

    // Подтверждаем жест: весь предпросмотр становится одной записью истории.
    pub fn commit_gesture(&mut self) -> GestureOutcome {
        // Забираем жест у контроллера: дальше он закрыт.
        let Some(mut gesture) = self.gesture.take() else {
            // Подтверждать нечего: сигнал пришёл от устаревшего кадра.
            return GestureOutcome::AlreadyClosed;
        };
        // Жест без единого изменения (нажатие без движения) истории не касается.
        if !gesture.changed_since(self.revision) {
            // Документ остался прежним: записи нет, и dirty пересчитывать незачем.
            return GestureOutcome::NothingChanged;
        }
        // Клип или ползунок увели и вернули: отменять потом было бы нечего.
        if self.document == *self.history.current() {
            self.document.forget_numbers();
            return GestureOutcome::NothingChanged;
        }
        // Номера созданного под рукой становятся выданными вместе с жестом.
        while self.document.confirm_numbers().is_err() {
            let place = self.document.viewpoint();
            self.document = self.history.current().clone();
            self.keep_open(place);
            self.replay(&mut gesture);
            self.settle();
        }
        // Собираем описание всего жеста: промежуточные значения в историю не попадают.
        let centers = self
            .document
            .keep_centered(self.history.current(), &self.knowledge);
        let cleanup = self.document.remove_emptied_tracks(self.history.current());
        if cleanup == TrackCleanup::Removed || centers == EditOutcome::Changed {
            self.revision = self.revision.advanced();
            self.savepoint.refresh(&self.document);
        }
        let change = gesture.take_description();
        // Записываем одно состояние документа на весь жест.
        self.history.record(&self.document, change.clone());
        // Возвращаем описание изменения интерфейсу для подписи.
        GestureOutcome::Committed(change)
    }

    // Отменяем жест: документ возвращается к состоянию до его начала.
    pub fn cancel_gesture(&mut self) -> GestureOutcome {
        // Забираем жест у контроллера: дальше он закрыт.
        let Some(gesture) = self.gesture.take() else {
            // Отменять нечего: сигнал пришёл от устаревшего кадра.
            return GestureOutcome::AlreadyClosed;
        };
        // Жест без изменений отмены не требует: документ и так стоит на месте.
        if !gesture.changed_since(self.revision) {
            // Ни записи, ни движения документа: отменять нечего.
            return GestureOutcome::NothingChanged;
        }
        // Возвращаем документ к состоянию на курсоре истории: это состояние до начала жеста.
        let shown = self.document.viewpoint();
        self.document = self.history.current().clone();
        self.keep_open(shown);
        self.settle();
        // Ревизия растёт вперёд: превью обязано увидеть возврат, а не принять старый кадр за свежий.
        self.revision = self.revision.advanced();
        // Пересчитываем признак несохранённых изменений от вернувшегося содержимого.
        self.savepoint.refresh(&self.document);
        // Отменённый жест не оставил записи: история осталась прежней.
        GestureOutcome::Cancelled
    }

    // Открыт ли жест прямо сейчас.
    pub fn gesture_active(&self) -> bool {
        // Интерфейс по этому признаку гасит кнопки истории и следит за отпусканием мыши.
        self.gesture.is_some()
    }

    // Отменяем последнее изменение.
    pub fn undo(&mut self) -> Result<HistoryOutcome, HistoryError> {
        self.typing = false;
        // Пока жест открыт, отменять нечего: предпросмотр ещё не стал записью истории.
        if self.gesture.is_some() {
            // Называем причину отказа: интерфейс объяснит её словами.
            return Err(HistoryError::GestureOpen);
        }
        // Берём состояние под курсором истории.
        match self.history.undo() {
            // Документ возвращается в прежнее состояние.
            Some(snapshot) => Ok(HistoryOutcome::Restored(self.restore(snapshot))),
            // Отменять нечего: история осталась прежней.
            None => Ok(HistoryOutcome::NothingToDo),
        }
    }

    // Повторяем отменённое изменение.
    pub fn redo(&mut self) -> Result<HistoryOutcome, HistoryError> {
        self.typing = false;
        // Пока жест открыт, повторять тоже нельзя: правило истории одно для обоих направлений.
        if self.gesture.is_some() {
            // Называем причину отказа: интерфейс объяснит её словами.
            return Err(HistoryError::GestureOpen);
        }
        // Берём состояние следующей записи истории.
        match self.history.redo() {
            // Документ возвращается к отменённому состоянию.
            Some(snapshot) => Ok(HistoryOutcome::Restored(self.restore(snapshot))),
            // Повторять нечего: история осталась прежней.
            None => Ok(HistoryOutcome::NothingToDo),
        }
    }

    /// Открывает монтаж и сообщает показу, что смотреть надо на другое.
    pub(super) fn show_sequence(&mut self, sequence: SequenceId) -> Result<(), CompoundOpError> {
        if sequence == self.document.open_sequence() {
            return Ok(());
        }
        self.document.enter_sequence(sequence)?;
        self.seen = self.document.seen(&self.knowledge);
        self.revision = self.revision.advanced();
        Ok(())
    }

    /// Открывает другой вид открытой графики.
    pub(super) fn show_look(&mut self, look: Option<Id>) {
        let before = self.document.viewpoint();
        self.document.wear_look(look);
        if self.document.viewpoint() != before {
            self.seen = self.document.seen(&self.knowledge);
            self.revision = self.revision.advanced();
        }
    }

    /// Показывает монтаж в другом формате кадра. `None` — в основном.
    pub(super) fn show_format(&mut self, format: Option<Id>) {
        let before = self.document.viewpoint();
        self.document.wear_format(format);
        if self.document.viewpoint() != before {
            self.seen = self.document.seen(&self.knowledge);
            self.revision = self.revision.advanced();
        }
    }

    /// Возвращённый из истории документ открывается на том монтаже, где была правка.
    fn keep_open(&mut self, place: Viewpoint) {
        if self.document.enter_sequence(place.sequence).is_err() {
            // Этого составного клипа в прежнем документе ещё нет: показываем главный монтаж.
            let entered = self.document.enter_sequence(SequenceId::Root);
            debug_assert!(entered.is_ok(), "главный монтаж есть всегда");
        }
        self.document.wear_look(place.look);
        self.document.wear_format(place.format);
    }

    // Заменяем живой документ состоянием из истории.
    fn restore(&mut self, snapshot: HistorySnapshot) -> CommandOutcome {
        // Состояние из истории становится живым документом.
        self.document = snapshot.document;
        self.keep_open(snapshot.place);
        self.settle();
        // Ревизия растёт вперёд, а не откатывается: превью не должно принять старый расчёт за свежий.
        self.revision = self.revision.advanced();
        // Признак несохранённых изменений считается от вернувшегося содержимого:
        // отмена обратно к сохранённому состоянию снова даёт чистый документ.
        self.savepoint.refresh(&self.document);
        // Описываем интерфейсу, какое изменение отменено (или повторено).
        CommandOutcome::new(self.revision, snapshot.change)
    }

    /// Сколько состояний помнит история и сколько памяти они занимают.
    pub fn history_size(&self) -> HistorySize {
        self.history.size()
    }

    // Есть ли что отменять: открытый жест гасит кнопку, потому что запись ещё не готова.
    pub fn can_undo(&self) -> bool {
        // Пока жест открыт, история недоступна.
        self.gesture.is_none() && self.history.can_undo()
    }

    // Есть ли что повторять: правило доступности то же, что у отмены.
    pub fn can_redo(&self) -> bool {
        // Пока жест открыт, история недоступна.
        self.gesture.is_none() && self.history.can_redo()
    }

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

    // Начинаем запись документа в файл.
    // Возвращаем метку и снимок документа; отказ приходит, если запись уже идёт.
    pub fn begin_save(&mut self, target: SaveTarget) -> Option<SaveBegin> {
        // Вторая запись поверх идущей не начинается: состояние честно остаётся «идёт запись».
        if self.savepoint.is_write_pending() {
            return None;
        }
        // Снимок документа берёт контрольная точка: он же станет эталоном после успеха.
        // Проект, которого в файле ещё не было, никого не копирует: этот файл у него первый.
        let is_copy = target == SaveTarget::OtherFile && self.savepoint.has_file();
        let own = self.savepoint.identity();
        let identity = if is_copy {
            let copy = self.fresh_identity();
            copy.map(|copy| own.map_or(ProjectIdentity::new(copy), |own| own.copied_as(copy)))
        } else {
            own
        };
        let confirmed = confirmed_of(self.gesture.as_ref(), &self.history, &self.document);
        Some(self.savepoint.begin_write(confirmed, identity))
    }

    /// Кто этот проект. `None` — его не назвали: порта личностей у контроллера нет, а в файле её не было.
    pub const fn identity(&self) -> Option<ProjectIdentity> {
        self.savepoint.identity()
    }

    fn fresh_identity(&self) -> Option<ProjectId> {
        self.identities.as_ref().map(|port| port.fresh())
    }

    /// Начинает автосохранение. Оно случается само, в том числе посреди движения руки, поэтому пишет
    /// последнее подтверждённое состояние: вещь на полпути или непринятая обрезка в файл не попадает.
    /// `None` — подтверждённого, чего ещё нет в файле, нет, либо запись уже идёт.
    pub fn begin_autosave(&mut self) -> Option<SaveBegin> {
        let confirmed = confirmed_of(self.gesture.as_ref(), &self.history, &self.document);
        if self.savepoint.is_write_pending() || self.savepoint.is_in_file(confirmed) {
            return None;
        }
        let identity = self.savepoint.identity();
        Some(self.savepoint.begin_write(confirmed, identity))
    }

    // Применяем успешную запись: эталоном становится именно записанный снимок.
    pub fn complete_save(&mut self, ticket: SaveTicket, written_at: SystemTime) -> bool {
        // Если документ ушёл вперёд во время записи, он останется несохранённым.
        self.savepoint
            .complete_write(ticket, written_at, &self.document)
    }

    // Применяем отказ записи: документ остаётся несохранённым.
    pub fn fail_save(&mut self, ticket: SaveTicket) -> bool {
        // Отказ относится только к своей записи: чужой ответ ничего не меняет.
        self.savepoint.fail_write(ticket, &self.document)
    }

    // Открываем другой документ вместо текущего: так работают New и Open проекта.
    // Открытый жест при этом прекращается, а история начинается заново: она принадлежит проекту.
    // Время записи приходит от файла; у нового проекта файла нет.
    pub fn replace_document(
        &mut self,
        // Документ, который становится живым.
        mut document: Project,
        // Откуда документ пришёл: у нового проекта файла нет.
        origin: DocumentOrigin,
    ) -> DocumentRevision {
        // Прежние файлы хранят дорожки, опустевшие после удалений. Уборка — не правка
        // пользователя: точка сохранения ниже берётся уже с чистого документа.
        if matches!(origin, DocumentOrigin::File { .. }) {
            document.remove_all_empty_tracks();
        }
        document.adopt_numbers();
        // Жест относился к прежнему проекту и не переносится на новый.
        self.gesture = None;
        // История нового проекта начинается с его собственного состояния.
        self.history = History::new(&document, self.history.limits());
        let known = match origin {
            DocumentOrigin::File { identity, .. } => identity,
            DocumentOrigin::New => None,
        };
        let identity = known.or_else(|| self.fresh_identity().map(ProjectIdentity::new));
        // Контрольная точка относится к новому документу: файл либо есть, либо его нет.
        self.savepoint = match origin {
            // Новый проект ещё не записывали: файла нет.
            DocumentOrigin::New => SavePoint::new(&document),
            // Прочитанный файл: время его записи приходит от файла.
            DocumentOrigin::File { written_at, .. } => SavePoint::from_file(&document, written_at),
        };
        self.savepoint.set_identity(identity);
        // Новый документ становится живым.
        self.document = document;
        // Номера материалов в другом проекте свои: прежние ответы к нему не относятся.
        self.knowledge = self.knowledge.for_another_project();
        self.settle();
        // Ревизия растёт, а не начинается сначала: превью не примет снимок старого проекта за новый.
        self.revision = self.revision.advanced();
        // Возвращаем ревизию, на которой стоит открытый документ.
        self.revision
    }
}

/// Отдельная функция, а не метод: точка сохранения меняется, пока документ только читают.
fn confirmed_of<'a>(
    gesture: Option<&OpenGesture>,
    history: &'a History,
    document: &'a Project,
) -> &'a Project {
    match gesture {
        Some(_) => history.current(),
        None => document,
    }
}
