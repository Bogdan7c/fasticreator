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
use crate::model::ids::ClipId;
use crate::model::project::Delivery;
use crate::model::project::{
    ClipOpError, ClipPace, CompoundOpError, EditOutcome, FrameEdit, FrameFormat, InsertedClip,
    InsertedMedia, MaskEdit, Material, Project, SequenceId, TableOutcome, TitleBehind,
    TrackCleanup, TrackingOutcome, Viewpoint,
};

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

/// Описание клипа, вставшего на свою или на новую дорожку.
fn placement_changes(placed: InsertedClip) -> impl Iterator<Item = DocumentChange> {
    let InsertedClip {
        clip,
        track,
        track_is_new,
    } = placed;
    track_is_new
        .then_some(DocumentChange::TrackInserted { track })
        .into_iter()
        .chain([DocumentChange::ClipInserted { track, clip }])
}

/// Перечисляет всё появившееся по порядку; основной клип последним — на нём останется
/// выделение.
fn media_placed(inserted: InsertedMedia) -> DocumentChange {
    let placed = inserted.sound.into_iter().chain([inserted.main]);
    DocumentChange::Group(placed.flat_map(placement_changes).collect())
}

/// То же и подстройка проекта под клип, если она была: отменяются они вместе.
fn first_media_placed(inserted: InsertedMedia, project_matched: bool) -> DocumentChange {
    let placed = media_placed(inserted);
    if project_matched {
        DocumentChange::Group(vec![placed, DocumentChange::ProjectMatchedToClip])
    } else {
        placed
    }
}

// Применяем одну команду к документу.
// Функция не знает про ревизию, историю и жесты: их ведёт владелец документа.
/// Выполняет многошаговую операцию над копией: отказ на полпути не трогает документ.
fn staged(
    document: &mut Project,
    operation: impl FnOnce(&mut Project) -> Result<DocumentChange, ClipOpError>,
) -> Result<DocumentChange, CommandError> {
    let mut attempt = document.clone();
    let change = operation(&mut attempt).map_err(CommandError::Clip)?;
    *document = attempt;
    Ok(change)
}

/// Выполняет команду. Номера новых объектов остаются в черновике документа, пока правку не подтвердят, а отказ и пустая
/// правка их возвращают: иначе следующий кадр той же пробы назвал бы новый клип иначе.
pub(super) fn apply_one(
    document: &mut Project,
    command: EditorCommand,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    let before = document.clone();
    let numbers = document.begin_numbering();
    // Списки видов и форматов правят в самом документе, а остальное — так, как это видит человек.
    let result = match command {
        // Новое издание шаблона приносит свои виды сразу все.
        EditorCommand::Compound(
            super::CompoundEdit::Look { .. }
            | super::CompoundEdit::MarkTemplate { .. }
            | super::CompoundEdit::AcceptTemplate {
                delivery: Delivery::Renew | Delivery::Swap { .. },
                ..
            },
        )
        | EditorCommand::Frames(_) => run_command(document, command, knowledge),
        // Таблица одна на все виды и форматы, поэтому диаграммы обновляются в основе.
        EditorCommand::EditTable(_)
        | EditorCommand::Compound(
            super::CompoundEdit::AddChart { .. } | super::CompoundEdit::EditChart { .. },
        ) => document.edit_base(
            |document| run_command(document, command.clone(), knowledge),
            |change| !change.is_unchanged(),
        ),
        // Содержимое составных клипов живёт в основном кадре: собирают и разбирают их тоже в нём.
        EditorCommand::Compound(
            super::CompoundEdit::Fold { .. } | super::CompoundEdit::BreakApart { .. },
        ) => document.edit_seen(
            |document| run_command(document, command.clone(), knowledge),
            |change| !change.is_unchanged(),
        ),
        command => document.edit_shown(
            |document| run_command(document, command.clone(), knowledge),
            |change| !change.is_unchanged(),
            knowledge,
        ),
    };
    if matches!(&result, Ok(change) if !change.is_unchanged()) {
        // Правка внутри составного клипа могла изменить его длину: клипы, которые показывают его
        // в других монтажах, следуют за ним той же правкой.
        document.follow_compounds();
        document.rejoin(&before);
    } else {
        document.return_numbers(numbers);
    }
    result
}

fn edit_formats(document: &mut Project, edit: FrameEdit) -> Result<DocumentChange, CommandError> {
    let is_new = matches!(edit, FrameEdit::Add { .. });
    let outcome = document.edit_formats(edit).map_err(CommandError::Clip)?;
    let added = document.formats().iter().last().map(FrameFormat::id);
    Ok(match (outcome, added.filter(|_| is_new)) {
        (EditOutcome::Unchanged, _) => DocumentChange::Unchanged,
        (EditOutcome::Changed, Some(format)) => DocumentChange::FormatAdded { format },
        (EditOutcome::Changed, None) => DocumentChange::FormatsChanged,
    })
}

fn run_command(
    // Документ, к которому применяется команда: живой или временная копия группы.
    document: &mut Project,
    // Команда монтажа.
    command: EditorCommand,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    // Разбираем команду по видам: каждая описывает одно намерение.
    match command {
        // Группу применяем на копии документа: части не должны расходиться.
        EditorCommand::Group(parts) => apply_parts(document, parts, knowledge),
        EditorCommand::Frames(edit) => edit_formats(document, edit),
        EditorCommand::ConnectClip { spec } => document
            .connect_clip(spec)
            .map(media_placed)
            .map_err(CommandError::Clip),
        EditorCommand::AddEffectLayer {
            effect,
            range,
            place,
        } => staged(document, |document| {
            document
                .insert_effect_layer(effect, range, place)
                .map(media_placed)
        }),
        EditorCommand::Compound(edit) => super::compounds::run(document, edit, knowledge),
        EditorCommand::Family(edit) => super::family::run(document, edit, knowledge),
        EditorCommand::PlaceSource {
            material,
            edit,
            at,
            links,
        } => staged(document, |document| {
            let matched = match material {
                Material::Media(media) => document.match_first_clip(media),
                Material::Compound(_) => false,
            };
            document
                .place_material(material, edit, at, links, knowledge)
                .map(|inserted| first_media_placed(inserted, matched))
        }),
        EditorCommand::InsertMedia { spec, place } => staged(document, |document| {
            let matched = spec
                .picture_source()
                .is_some_and(|media| document.match_first_clip(media));
            document
                .insert_media(spec, place)
                .map(|inserted| first_media_placed(inserted, matched))
        }),
        // Добавление медиаисточника: идентификатор выдаёт владелец документа.
        EditorCommand::AddMediaSource { spec } => document
            .add_source(spec)
            .map(|media| DocumentChange::MediaSourceAdded { media })
            .map_err(CommandError::Model),
        // Удаление медиаисточника: политика решает судьбу используемого материала.
        EditorCommand::RemoveMediaSource { media, policy } => document
            .remove_media_source(media, policy)
            .map(|outcome| DocumentChange::MediaSourceRemoved {
                // Источник, который ушёл из документа.
                media: outcome.media,
                // Клипы, которые ушли вместе с ним.
                clips: outcome.clips,
            })
            .map_err(CommandError::Media),
        // Relink меняет ровно path source; документ проверяет существование и пустой ввод.
        EditorCommand::RelinkMediaSource { media, path } => document
            .relink_media_source(media, &path)
            .map(|outcome| edited(outcome, DocumentChange::MediaSourceRelinked { media }))
            .map_err(CommandError::Media),
        EditorCommand::SetSourceColor { sources, color } => document
            .set_source_color(&sources, color)
            .map(|outcome| edited(outcome, DocumentChange::SourceColorSet { sources }))
            .map_err(CommandError::Media),
        EditorCommand::DeleteClips { clips, gap, links } => staged(document, |document| {
            document
                .delete_clips(&clips, gap, links, knowledge)
                .map(|clips| DocumentChange::ClipsDeleted { clips })
        }),
        EditorCommand::SplitClips { clips, at, links } => staged(document, |document| {
            document
                .split_clips(&clips, at, links)
                .map(|rights| DocumentChange::ClipsSplit { rights })
        }),
        EditorCommand::TrimClipsTo {
            clips,
            edge,
            at,
            gap,
            links,
        } => staged(document, |document| {
            document
                .trim_clips_to(&clips, edge, at, gap, links)
                .map(|()| DocumentChange::ClipsRearranged)
        }),
        EditorCommand::CloseGap { track, at, links } => staged(document, |document| {
            document
                .close_gap(track, at, links)
                .map(|()| DocumentChange::ClipsRearranged)
        }),
        EditorCommand::SetClipsReversed {
            clips,
            reversed,
            links,
        } => staged(document, |document| {
            document
                .set_clips_reversed(&clips, reversed, links)
                .map(|outcome| edited(outcome, DocumentChange::ClipsReversed))
        }),
        EditorCommand::FreezeFrame {
            clip,
            at,
            duration,
            links,
        } => staged(document, |document| {
            document
                .freeze_frame(clip, at, duration, links)
                .map(|clip| DocumentChange::FrameFrozen { clip })
        }),
        EditorCommand::RemoveRanges {
            ranges,
            gap,
            spared,
        } => staged(document, |document| {
            document
                .remove_ranges(&ranges, gap, &spared, knowledge)
                .map(|clips| DocumentChange::ClipsDeleted { clips })
        }),
        EditorCommand::FixSpeech { media, fix, heard } => staged(document, |document| {
            document
                .fix_speech(media, fix, heard, knowledge)
                .map(|outcome| edited(outcome, DocumentChange::SpeechFixed))
        }),
        EditorCommand::RestoreCuts { places, spared } => staged(document, |document| {
            document
                .restore_cuts(places, &spared, knowledge)
                .map(|outcome| edited(outcome, DocumentChange::ClipsRearranged))
        }),
        EditorCommand::FineTrim { trim, by } => staged(document, |document| {
            document
                .fine_trim(&trim, by)
                .map(|outcome| edited(outcome, DocumentChange::ClipsRearranged))
        }),
        EditorCommand::SetClipsEnabled {
            clips,
            enabled,
            links,
        } => staged(document, |document| {
            document
                .set_clips_enabled(&clips, enabled, links)
                .map(|outcome| edited(outcome, DocumentChange::ClipsEnabledChanged))
        }),
        EditorCommand::SetClipFades { clip, fades } => document
            .set_clip_fades(clip, fades)
            .map(|outcome| edited(outcome, DocumentChange::ClipFadesChanged))
            .map_err(CommandError::Clip),
        EditorCommand::EditClipMotion { clip, edit } => document
            .edit_clip_motion(clip, edit, knowledge)
            .map(|outcome| edited(outcome, DocumentChange::ClipMotionsChanged))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipEnds { clip, ends } => document
            .set_clip_ends(clip, ends)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipsBlur { clips, blur } => staged(document, |document| {
            document
                .set_clips_blur(&clips, blur)
                .map(|outcome| edited(outcome, DocumentChange::ClipMotionsChanged))
        }),
        EditorCommand::SetClipVoiceCare { clip, care } => document
            .set_clip_voice_care(clip, care)
            .map(|outcome| edited(outcome, DocumentChange::ClipVolumeChanged))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipSteadiness { clip, steadiness } => document
            .set_clip_steadiness(clip, steadiness)
            .map(|outcome| edited(outcome, DocumentChange::TrackingChanged))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipVolumeLine { clip, line } => document
            .set_clip_volume_line(clip, line)
            .map(|outcome| edited(outcome, DocumentChange::ClipVolumeChanged))
            .map_err(CommandError::Clip),
        EditorCommand::PasteClipAttributes { fragment, clips } => staged(document, |document| {
            document
                .paste_clip_attributes(&fragment, &clips)
                .map(|outcome| edited(outcome, DocumentChange::AttributesPasted))
        }),
        EditorCommand::PasteClipEffects { fragment, clips } => staged(document, |document| {
            document
                .paste_clip_effects(&fragment, &clips)
                .map(|outcome| edited(outcome, DocumentChange::AttributesPasted))
        }),
        // Вставка clipboard остаётся одной документной командой: Project выдаёт IDs и делает
        // проверку всех дорожек атомарно, поэтому history никогда не увидит половину вставки.
        EditorCommand::PasteClipFragment {
            fragment,
            at,
            links,
        } => document
            .paste_clip_fragment(&fragment, at, links)
            .map(|clips| DocumentChange::ClipsPasted { clips })
            .map_err(CommandError::Clip),
        EditorCommand::PlaceRows { clip, rows, links } => document
            .place_rows(clip, rows, links)
            .map(|clips| DocumentChange::ClipsPasted { clips })
            .map_err(CommandError::Clip),
        // Переезд клипа: описание называет клип и дорожку, на которой он оказался.
        EditorCommand::MoveClip {
            clip,
            to_track,
            start,
        } => document
            .move_clip(clip, to_track, start)
            .map(|outcome| edited(outcome, DocumentChange::ClipMoved { clip, to_track }))
            .map_err(CommandError::Clip),
        // Переезд на новую дорожку: дорожка и переезд — одна правка, поэтому и описание одно.
        EditorCommand::MoveToNewTrack(row) => {
            let clips: Vec<ClipId> = row.clips.iter().map(|(clip, _)| *clip).collect();
            document
                .move_clips_to_new_track(row)
                .map(|track| {
                    // Сначала дорожка, затем переезды: в этом порядке их показывает интерфейс.
                    let moved = clips.into_iter().map(|clip| DocumentChange::ClipMoved {
                        clip,
                        to_track: track,
                    });
                    let inserted = std::iter::once(DocumentChange::TrackInserted { track });
                    DocumentChange::Group(inserted.chain(moved).collect())
                })
                .map_err(CommandError::Clip)
        }
        EditorCommand::ClearSpot { spot, keep, links } => staged(document, |document| {
            document.clear_spot(spot, &keep, links, knowledge)?;
            Ok(DocumentChange::SpotCleared)
        }),
        // Обрезка края: описание называет клип и сдвинутый край.
        EditorCommand::TrimClip { clip, edge, at } => document
            .trim_clip(clip, edge, at)
            .map(|outcome| edited(outcome, DocumentChange::ClipTrimmed { clip, edge }))
            .map_err(CommandError::Clip),
        // Правка свойств клипа: стиль приходит готовым значением.
        EditorCommand::SetClipStyle { clip, style } => document
            .set_clip_style(clip, style, knowledge)
            .map(|outcome| edited(outcome, DocumentChange::ClipStyleChanged { clip }))
            .map_err(CommandError::Clip),
        // Ключ добавляется или обновляется в точной clip-local позиции.
        EditorCommand::SetClipKeyframe {
            clip,
            parameter,
            at,
            value,
        } => document
            .set_clip_keyframe(clip, parameter, at, value)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipPathPoint {
            clip,
            at,
            place,
            bend,
        } => document
            .set_clip_path_point(clip, at, place, bend)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::EditClipPath { clip, edit } => document
            .edit_clip_path(clip, edit)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipPlaceAxes { clip, axes } => document
            .set_clip_place_axes(clip, axes)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipPivot {
            clip,
            pivot,
            seen_at,
        } => document
            .set_clip_pivot(clip, pivot, seen_at, knowledge)
            .map(|outcome| edited(outcome, DocumentChange::ClipStyleChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::HoldClipInPlace { clip, by } => document
            .hold_in_place(clip, by)
            .map(|outcome| edited(outcome, DocumentChange::ClipStyleChanged { clip }))
            .map_err(CommandError::Clip),
        // Удаление адресует только выбранный ключ и сохраняет остальные дорожки.
        EditorCommand::DeleteClipKeyframe {
            clip,
            parameter,
            at,
        } => document
            .delete_clip_keyframe(clip, parameter, at)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        // Перенос не допускает дубликатов: ошибка приходит наверх без частичной правки.
        EditorCommand::MoveClipKeyframes { clip, keys, by } => document
            .move_clip_keyframes(clip, &keys, by)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::LeadClipKnob {
            clip,
            parameter,
            lead,
        } => {
            let is_formula = lead.as_ref().is_some_and(|lead| lead.formula().is_some());
            let outcome = document
                .lead_clip_knob(clip, parameter, lead.map(|lead| *lead))
                .map_err(CommandError::Clip)?;
            Ok(edited(
                outcome,
                if is_formula {
                    DocumentChange::FormulaTyped { clip }
                } else {
                    DocumentChange::ClipKeyframesChanged { clip }
                },
            ))
        }
        EditorCommand::RecordClipKnobs { clip, takes, care } => document
            .record_clip_knobs(clip, &takes, care)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::BakeClipLead { clip, parameter } => {
            let outcome = document
                .bake_clip_lead(clip, parameter)
                .map_err(CommandError::Clip)?;
            Ok(edited(
                outcome,
                DocumentChange::ClipKeyframesChanged { clip },
            ))
        }
        EditorCommand::RepeatClipKeyframes {
            clip,
            parameter,
            way,
        } => document
            .repeat_clip_keyframes(clip, parameter, way)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipKeyframeEasing {
            clip,
            parameter,
            at,
            easing,
        } => document
            .set_clip_keyframe_easing(clip, parameter, at, easing)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::StopClipAnimation {
            clip,
            parameter,
            value,
        } => document
            .stop_clip_animation(clip, parameter, value)
            .map(|outcome| edited(outcome, DocumentChange::ClipKeyframesChanged { clip }))
            .map_err(CommandError::Clip),
        // Правка скорости клипа.
        EditorCommand::SetClipSpeeds { paces, gap, links } => staged(document, |document| {
            let changed = |pace: &ClipPace| DocumentChange::ClipSpeedChanged { clip: pace.clip };
            let change = match paces.as_slice() {
                [only] => changed(only),
                several => DocumentChange::Group(several.iter().map(changed).collect()),
            };
            document
                .retime_clips(paces, gap, links)
                .map(|outcome| edited(outcome, change))
        }),
        EditorCommand::SetClipSpeedRendering { clip, rendering } => document
            .set_clip_speed_rendering(clip, rendering)
            .map(|outcome| edited(outcome, DocumentChange::ClipSpeedChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::PlaceCaptions { captions, dress } => staged(document, |document| {
            document
                .place_captions(captions, &dress, knowledge)
                .map(|outcome| edited(outcome, DocumentChange::CaptionsPlaced))
        }),
        EditorCommand::EditCaptions { edits } => staged(document, |document| {
            document
                .edit_captions(&edits, knowledge)
                .map(|outcome| edited(outcome, DocumentChange::CaptionsRestyled))
        }),
        EditorCommand::EditClipText { clip, edit } => {
            let change = if edit.changes_letters() {
                DocumentChange::ClipTextChanged { clip }
            } else {
                DocumentChange::ClipTextStyleChanged { clip }
            };
            document
                .edit_clip_text(clip, edit, knowledge)
                .map(|outcome| edited(outcome, change))
                .map_err(CommandError::Clip)
        }
        EditorCommand::FrameClipShape { clip, area, at } => document
            .frame_clip_shape(clip, area, at)
            .map(|outcome| edited(outcome, DocumentChange::ClipShapeChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::EditClipShape { clip, edit } => document
            .edit_clip_shape(clip, edit)
            .map(|outcome| edited(outcome, DocumentChange::ClipShapeChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::EditPins { clip, edit } => super::pin_edit::run(document, clip, edit),
        EditorCommand::EditCopies { clip, edit } => {
            super::copies_edit::run(document, clip, edit, knowledge)
        }
        EditorCommand::EditPhysics { clip, edit } => {
            super::physics_edit::run(document, clip, edit, knowledge)
        }
        EditorCommand::EditParticles { clip, edit } => {
            super::particles_edit::run(document, clip, edit)
        }
        EditorCommand::EditOutsideList { compound, edit } => document
            .edit_outside_list(compound, edit)
            .map(|outcome| edited(outcome, DocumentChange::OutsideListChanged { compound }))
            .map_err(CommandError::Clip),
        EditorCommand::EditOutside { clip, edit } => {
            let change = if edit.changes_letters() {
                DocumentChange::ClipTextChanged { clip }
            } else {
                DocumentChange::ClipShapeChanged { clip }
            };
            document
                .edit_outside(clip, edit)
                .map(|outcome| edited(outcome, change))
                .map_err(CommandError::Clip)
        }
        EditorCommand::ResetPaint { clip } => document
            .reset_paint(clip)
            .map(|outcome| edited(outcome, DocumentChange::ClipShapeChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::RepaintClip { clip, colors } => document
            .repaint_clip(clip, &colors)
            .map(|outcome| edited(outcome, DocumentChange::ClipShapeChanged { clip }))
            .map_err(CommandError::Clip),
        // Новый instance получает ID у документа; UI не придумывает его из позиции строки.
        EditorCommand::AddClipEffect {
            clip,
            kind,
            placement,
        } => document
            .place_clip_effect(clip, kind, placement)
            .map(|_| DocumentChange::ClipEffectsChanged { clip })
            .map_err(CommandError::Clip),
        EditorCommand::SetClipEffectEnabled {
            clip,
            effect,
            enabled,
        } => document
            .set_clip_effect_enabled(clip, effect, enabled)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::RenameClipEffect { clip, effect, name } => document
            .rename_clip_effect(clip, effect, name)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::SetClipEffectKind { clip, effect, kind } => document
            .set_clip_effect_kind(clip, effect, kind)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::ChangeEffectCode { clip, effect, code } => document
            .change_effect_code(clip, effect, &code)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::UpdateEffectEverywhere { code } => {
            let outcome = document.update_effect_everywhere(&code);
            Ok(edited(outcome, DocumentChange::EffectUpdated))
        }
        EditorCommand::RemoveClipEffect { clip, effect } => document
            .remove_clip_effect(clip, effect)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::PutTitleBehind { clip, mask, text } => staged(document, |document| {
            let TitleBehind { title, object } =
                document.put_title_behind(clip, mask, &text, knowledge)?;
            // Титр последним: выделение останется на нём.
            let placed = object.into_iter().chain([title]);
            let changes = placed.flat_map(|(track, clip)| {
                [
                    DocumentChange::TrackInserted { track },
                    DocumentChange::ClipInserted { track, clip },
                ]
            });
            Ok(DocumentChange::Group(changes.collect()))
        }),
        EditorCommand::EditClipMask { clip, edit } => edit_mask(document, clip, edit, knowledge),
        EditorCommand::EditTracking(edit) => staged(document, |document| {
            document
                .edit_tracking(edit, knowledge)
                .map(|outcome| match outcome {
                    TrackingOutcome::Added(object) => DocumentChange::ObjectTracked { object },
                    TrackingOutcome::Edited(outcome) => {
                        edited(outcome, DocumentChange::TrackingChanged)
                    }
                })
        }),
        EditorCommand::EditTable(edit) => staged(document, |document| {
            document
                .edit_table(edit, knowledge)
                .map(|outcome| match outcome {
                    TableOutcome::Added(table) => DocumentChange::TableAdded { table },
                    TableOutcome::Edited(outcome) => edited(outcome, DocumentChange::TableChanged),
                })
        }),
        EditorCommand::MoveClipEffect {
            clip,
            effect,
            placement,
        } => document
            .move_clip_effect(clip, effect, placement)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::ShareClipEffect {
            clip,
            effect,
            target,
        } => document
            .share_clip_effect(clip, effect, target)
            .map(|outcome| edited(outcome, DocumentChange::EffectUpdated))
            .map_err(CommandError::Clip),
        EditorCommand::AddSharedEffect { clips, kind } => document
            .add_shared_effect(&clips, kind)
            .map(|_| DocumentChange::EffectUpdated)
            .map_err(CommandError::Clip),
        EditorCommand::DetachClipEffect { clip, effect } => document
            .detach_clip_effect(clip, effect)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::RemoveSharedEffect { clip, effect } => document
            .remove_shared_effect(clip, effect)
            .map(|outcome| edited(outcome, DocumentChange::EffectUpdated))
            .map_err(CommandError::Clip),
        EditorCommand::AddEffectFolder { clip, content } => document
            .add_effect_folder(clip, content)
            .map(|_| DocumentChange::ClipEffectsChanged { clip })
            .map_err(CommandError::Clip),
        EditorCommand::EditEffectFolder { clip, folder, edit } => document
            .edit_effect_folder(clip, folder, edit)
            .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
            .map_err(CommandError::Clip),
        EditorCommand::AddTransition {
            joint,
            duration,
            kind,
        } => document
            .add_transition(joint, duration, kind)
            .map(|transition| DocumentChange::TransitionAdded { transition })
            .map_err(CommandError::Clip),
        EditorCommand::SetTransitionKind { transition, kind } => document
            .set_transition_kind(transition, kind)
            .map(|outcome| edited(outcome, DocumentChange::TransitionChanged { transition }))
            .map_err(CommandError::Clip),
        EditorCommand::SetTransitionDuration {
            transition,
            duration,
        } => document
            .set_transition_duration(transition, duration)
            .map(|outcome| edited(outcome, DocumentChange::TransitionChanged { transition }))
            .map_err(CommandError::Clip),
        EditorCommand::RemoveTransition { transition } => document
            .remove_transition(transition)
            .map(|outcome| edited(outcome, DocumentChange::TransitionRemoved { transition }))
            .map_err(CommandError::Clip),
        EditorCommand::AddVoiceTake {
            source,
            place,
            older,
        } => {
            let mut attempt = document.clone();
            let media = attempt.add_source(source).map_err(CommandError::Model)?;
            let inserted = attempt
                .insert_voice_take(media, place, &older)
                .map_err(CommandError::Clip)?;
            *document = attempt;
            let added = DocumentChange::MediaSourceAdded { media };
            Ok(DocumentChange::Group(vec![added, media_placed(inserted)]))
        }
        EditorCommand::ChangeTrackEffects { track, change } => document
            .change_track_effects(track, change)
            .map(|outcome| edited(outcome, DocumentChange::TrackStateChanged { track }))
            .map_err(CommandError::Clip),
        // Правка состояния дорожки: видимость, блокировка или звук.
        EditorCommand::SetTrackState { track, state } => document
            .set_track_state(track, state)
            .map(|outcome| edited(outcome, DocumentChange::TrackStateChanged { track }))
            .map_err(CommandError::Clip),
        // Замена настроек проекта: настройки приходят уже проверенными.
        EditorCommand::SetProjectSettings { settings } => Ok(edited(
            // Настройки проверяются конструкторами `ProjectSettings`, а не здесь.
            document.set_settings(settings),
            // Подпись изменения: настройки проекта заменены.
            DocumentChange::SettingsChanged,
        )),
        // Новый маркер на линейке.
        EditorCommand::AddMarker { at } => document
            .add_marker(at)
            .map(|marker| DocumentChange::MarkerAdded { marker })
            .map_err(CommandError::Marker),
        // Сдвиг маркера по линейке.
        EditorCommand::MoveMarker { marker, at } => document
            .move_marker(marker, at)
            .map(|outcome| edited(outcome, DocumentChange::MarkerMoved { marker }))
            .map_err(CommandError::Marker),
        // Снятие маркера с линейки.
        EditorCommand::DeleteMarker { marker } => document
            .delete_marker(marker)
            .map(|removed| DocumentChange::MarkerDeleted {
                marker: removed.id(),
            })
            .map_err(CommandError::Marker),
        // Подпись маркера: строка нормализуется владельцем документа.
        EditorCommand::RenameMarker { marker, name } => document
            .rename_marker(marker, &name)
            .map(|outcome| edited(outcome, DocumentChange::MarkerRenamed { marker }))
            .map_err(CommandError::Marker),
        // Связь клипов: метку группы выдаёт владелец документа.
        EditorCommand::LinkClips { clips } => document
            .link_clips(&clips)
            .map(|(group, outcome)| edited(outcome, DocumentChange::ClipsLinked { group }))
            .map_err(CommandError::Clip),
        // Снятие связи: клипы становятся независимыми.
        EditorCommand::UnlinkClips { clips } => document
            .unlink_clips(&clips)
            .map(|outcome| {
                // Описание помнит, с каких клипов снята связь.
                edited(
                    outcome,
                    DocumentChange::ClipsUnlinked {
                        // Клипы в том порядке, в котором их просили отвязать.
                        clips: clips.clone(),
                    },
                )
            })
            .map_err(CommandError::Clip),
    }
}

// Применяем группу команд на копии документа: либо все части, либо ни одна.
fn apply_parts(
    // Документ, который меняется только при полном успехе группы.
    document: &mut Project,
    // Части группы в порядке применения.
    parts: Vec<EditorCommand>,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    // Копия документа отделяет попытку группы от настоящего документа.
    // Копия делается на явную групповую команду, а не на каждый кадр отрисовки.
    let mut staged = document.clone();
    // Пока клипы группы переезжают по одному, склейки расходятся и переходы пропадают;
    // правке одной геометрии их можно вернуть в конце.
    let transitions = parts
        .iter()
        .all(EditorCommand::only_moves_clips)
        .then(|| staged.remembered_transitions());
    // Собираем описания изменений частей в порядке команд.
    let mut changes = Vec::with_capacity(parts.len());
    // Применяем части по порядку к копии документа.
    for (part, command) in parts.into_iter().enumerate() {
        // Разбираем результат части, называя её номер при отказе.
        match apply_one(&mut staged, command, knowledge) {
            // Часть применилась: запоминаем её изменение.
            Ok(change) => changes.push(change),
            // Отказ любой части отменяет группу целиком: копия просто выбрасывается.
            Err(cause) => {
                return Err(CommandError::Group {
                    part,
                    cause: Box::new(cause),
                });
            }
        }
    }
    if let Some(transitions) = transitions {
        staged.revive_transitions(&transitions);
    }
    // Схлопываем изменения частей в одно описание.
    let change = DocumentChange::group(changes);
    // Копия становится документом только после успеха всех частей группы.
    if !change.is_unchanged() {
        // Переносим готовый результат в живой документ одним присваиванием.
        *document = staged;
    }
    // Возвращаем описание изменения группы.
    Ok(change)
}

fn edit_mask(
    document: &mut Project,
    clip: ClipId,
    edit: MaskEdit,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    let added_to = match edit {
        MaskEdit::Add { owner, .. } => Some(owner),
        _ => None,
    };
    let outcome = document
        .edit_clip_mask(clip, edit, knowledge)
        .map_err(CommandError::Clip)?;
    // Новая маска встаёт в конец списка своего владельца.
    let added = added_to
        .and_then(|owner| document.clip(clip)?.masks_of(owner)?.masks().last())
        .map(|mask| DocumentChange::MaskAdded {
            clip,
            mask: mask.id(),
        });
    let change = added.unwrap_or(DocumentChange::ClipMasksChanged { clip });
    Ok(edited(outcome, change))
}

// Превращаем итог правки в описание изменения: no-op остаётся no-op.
fn edited(
    // Итог правки значения из модели документа.
    outcome: EditOutcome,
    // Описание изменения, если значение действительно поменялось.
    change: DocumentChange,
) -> DocumentChange {
    // Разбираем два честных исхода правки.
    match outcome {
        // Значение изменилось: описываем изменение для интерфейса и истории.
        EditOutcome::Changed => change,
        // Значение уже было таким: документ остался прежним.
        EditOutcome::Unchanged => DocumentChange::Unchanged,
    }
}
