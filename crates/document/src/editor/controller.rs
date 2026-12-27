//! Владелец документа: единственная точка монтажных изменений.
//!
//! Контроллер держит `Project`, применяет команды и ведёт историю правок. Он не знает,
//! кто их отправил: кнопка, shortcut или контекстное меню идут одним путём и получают один результат.
//! Декодер, превью и медиасервисы сюда не входят: контроллер документа не владеет воспроизведением,
//! поэтому Undo и Redo не обращаются ни к какому медиасервису — они работают со снимками документа.
//!
//! Куда клиент смотрит, контроллер тоже не знает: каждая правка сама называет место ([`Place`]), а документ хранится без
//! всякого взгляда. Прочитать его из своего места помогает [`Readings`](crate::model::readings::Readings).
//!
//! Четыре величины не смешиваются:
//! - подтверждённый документ — то, что записано в историю, попадёт в файл и в экспорт;
//! - жест [`OpenGesture`] — отдельный снимок поверх него, который видит только тот, кто ведёт рукой;
//! - ревизия [`DocumentRevision`] называет версию подтверждённого документа;
//! - контрольная точка [`SavePoint`] говорит, отличается ли документ от сохранённого.

// Импортируем системное время: время сохранения приходит от успешной записи файла.
use crate::model::knowledge::Knowledge;
use std::{mem, time::SystemTime};

// Импортируем типы документа, которые нужны применению команд.
use crate::model::identity::{IdentitySource, ProjectId, ProjectIdentity};
use crate::model::project::{Place, Project};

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
use super::basis::Basis;
use super::outcome::{DocumentChange, Snapshots};
use super::publish::{Edited, Prepared, carry_out_in_hand, tidy_after};
// Импортируем контрольную точку сохранения и её состояние для интерфейса.
use super::savepoint::{DocumentOrigin, SaveBegin, SavePoint, SaveState, SaveTarget, SaveTicket};
// Импортируем результат команды и ревизию через реэкспорт модуля.
use super::{CommandOutcome, DocumentRevision};

// Владелец документа проекта: хранит его, применяет команды и ведёт историю правок.
#[derive(Debug)]
pub struct EditorController {
    /// Подтверждённый документ: он же стоит под курсором истории. Незаконченный жест в него не входит.
    confirmed: Project,
    // Ревизия документа: растёт только на настоящем изменении и никогда не откатывается назад.
    revision: DocumentRevision,
    // История правок: состояния документа для Undo и Redo.
    history: History,
    /// Открытый жест со своим снимком: пока он есть, история ждёт подтверждения.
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

/// Куда в истории ложится подтверждённая правка.
#[derive(Clone, Copy)]
enum Entry {
    /// Своя запись. Буквы одного набора складываются в одну.
    Own,
    /// Дописывает последнюю: отменяются они вместе.
    Last,
}

// Реализация владельца документа.
impl EditorController {
    // Открываем контроллер над готовым документом: документ приходит из набора или файла проекта.
    pub fn new(document: Project) -> Self {
        Self::with_history(document, HistoryLimits::default())
    }

    /// То же с историей другой длины. Пределы остаются и у следующих открытых проектов.
    pub fn with_history(mut document: Project, limits: HistoryLimits) -> Self {
        document.stand_back();
        document.adopt_numbers();
        document.tie_together(&Knowledge::default());
        // История и контрольная точка начинаются от одного и того же состояния документа.
        Self {
            // Документ открывается на первой записи истории.
            history: History::new(&document, limits),
            // Точка сохранения берёт эталоном загруженный документ.
            savepoint: SavePoint::new(&document),
            // Документ проекта.
            confirmed: document,
            // До первой команды документ стоит на начальной ревизии.
            revision: DocumentRevision::INITIAL,
            // Жеста на старте нет.
            gesture: None,
            typing: false,
            knowledge: Knowledge::default(),
            identities: None,
        }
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
    // Вместе с жестом, если он открыт: так документ видит тот, кто ведёт рукой.
    pub fn document(&self) -> &Project {
        self.gesture
            .as_ref()
            .map_or(&self.confirmed, OpenGesture::shown)
    }

    /// Последнее подтверждённое состояние: без вещи, которую ещё тянут, и без непринятой обрезки. Виды
    /// графики лежат в нём отдельно от содержимого, как и в файле.
    ///
    /// Его пишут в файл, отдают экспорту и показывают всем, кроме того, кто ведёт рукой.
    pub const fn confirmed_document(&self) -> &Project {
        &self.confirmed
    }

    /// Документ, от которого считается перетаскивание: кадр предпросмотра в него не входит.
    pub fn document_before_preview(&self) -> &Project {
        self.gesture
            .as_ref()
            .map_or(&self.confirmed, OpenGesture::base)
    }

    /// Что сейчас посчитано о документе: с этим набором его и читают.
    pub const fn knowledge(&self) -> &Knowledge {
        &self.knowledge
    }

    /// Принимает новые ответы служб. Документ, его версия, история и признак сохранности остаются прежними, а картинка
    /// от ответов меняется: читают документ вместе с ними.
    pub fn learn(&mut self, knowledge: Knowledge) {
        self.knowledge = knowledge;
    }

    /// Версия подтверждённого документа. Ни навигация, ни кадры предпросмотра её не меняют.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    pub fn finish_typing(&mut self) {
        self.typing = false;
    }

    // Применяем команду к документу и описываем произошедшее.
    // Отказ не оставляет частичных изменений: документ либо меняется целиком, либо не меняется.
    // Пока открыт жест, команда в его месте входит в этот жест и отдельной записи истории не создаёт.
    pub fn apply(
        &mut self,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let Some(gesture) = &mut self.gesture else {
            let edited = self.prepare(place, &command)?;
            return Ok(self.confirm(place, edited, Entry::Own));
        };
        if gesture.place() != place {
            return self.apply_beside_gesture(place, command);
        }
        let before = gesture.shown().clone();
        let change = gesture.step(command, &under_the_hand(place, &self.knowledge))?;
        let after = gesture.shown().clone();
        self.savepoint.refresh(&after);
        let snapshots = Snapshots { before, after };
        Ok(CommandOutcome::new(self.revision, place, change, snapshots))
    }

    /// Применяет правку, которую делает не рука, держащая жест: файл разобрался, служба ответила.
    ///
    /// Правка сразу становится своей записью истории, а жест повторяется поверх неё. Поэтому Escape её не
    /// стирает, а Undo отменяет отдельно. Без жеста это обычная команда.
    pub fn apply_beside_gesture(
        &mut self,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let edited = self.prepare(place, &command)?;
        self.typing &= self.gesture.is_none();
        let outcome = self.confirm(place, edited, Entry::Own);
        if let Some(gesture) = &mut self.gesture
            && !outcome.change().is_unchanged()
        {
            let apply = under_the_hand(gesture.place(), &self.knowledge);
            gesture.replay_on(&self.confirmed, &apply);
            self.savepoint.refresh(gesture.shown());
        }
        Ok(outcome)
    }

    /// Доделывает правку, результат которой пришёл позже неё: титр бросили на лицо, а путь лица нашёлся через несколько
    /// секунд. Если с ревизии `since` документ никто не трогал, отмена вернёт сразу к началу той правки. Иначе это
    /// обычная новая правка: чужое вместе с ней не отменяется.
    pub fn complete(
        &mut self,
        since: DocumentRevision,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        if self.revision != since || self.gesture.is_some() {
            return self.apply(place, command);
        }
        let edited = self.prepare(place, &command)?;
        self.typing = false;
        Ok(self.confirm(place, edited, Entry::Last))
    }

    /// Готовит правку над подтверждённым документом и закрепляет её номера. Заняла их правка соседнего снимка — готовит
    /// заново.
    fn prepare(&self, place: Place, command: &EditorCommand) -> Result<Edited, CommandError> {
        loop {
            let basis = Basis::AsShown(&self.knowledge);
            let prepared = Prepared::on(&self.confirmed, place, command.clone(), basis)?;
            if let Ok(edited) = prepared.confirm() {
                return Ok(edited);
            }
        }
    }

    /// Делает подготовленную правку новой версией документа. Пустая ни версии, ни записи истории не оставляет: иначе
    /// превью и история обманывались бы.
    fn confirm(&mut self, place: Place, edited: Edited, entry: Entry) -> CommandOutcome {
        let Edited { document, change } = edited;
        let before = self.confirmed.clone();
        if !change.is_unchanged() {
            self.confirmed = document;
            self.revision = self.revision.advanced();
            self.remember(place, change.clone(), entry);
            self.savepoint.refresh(&self.confirmed);
        }
        let after = self.confirmed.clone();
        let snapshots = Snapshots { before, after };
        CommandOutcome::new(self.revision, place, change, snapshots)
    }

    fn remember(&mut self, place: Place, change: DocumentChange, entry: Entry) {
        let is_typing = change.is_typing();
        match entry {
            Entry::Last if self.history.amend(&self.confirmed) => return,
            Entry::Own if self.typing && is_typing => {
                self.history.extend(&self.confirmed, place, change);
            }
            Entry::Own | Entry::Last => self.history.record(&self.confirmed, place, change),
        }
        self.typing = is_typing && matches!(entry, Entry::Own);
    }

    /// Показывает жест: документ на момент нажатия плюс эта команда.
    ///
    /// Прошлый кадр того же жеста забывается целиком. Вне жеста это обычная команда.
    pub fn preview(
        &mut self,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let Some(gesture) = self.gesture.as_mut().filter(|open| open.place() == place) else {
            return self.apply(place, command);
        };
        let before = gesture.shown().clone();
        let change = gesture.preview(command, &under_the_hand(place, &self.knowledge))?;
        let after = gesture.shown().clone();
        if !change.is_unchanged() {
            self.savepoint.refresh(&after);
        }
        let snapshots = Snapshots { before, after };
        Ok(CommandOutcome::new(self.revision, place, change, snapshots))
    }

    /// Под рукой некуда встать: монтаж показан таким, каким был до жеста.
    pub fn preview_nothing(&mut self) {
        if let Some(gesture) = &mut self.gesture {
            gesture.preview_nothing();
            self.savepoint.refresh(gesture.shown());
        }
    }

    /// Открывает жест в месте `place`: дальше документ меняется живым предпросмотром, а история ждёт подтверждения.
    pub fn begin_gesture(&mut self, place: Place) -> Result<(), GestureError> {
        // Второй жест перепутал бы записи истории, поэтому вложенные жесты запрещены.
        if self.gesture.is_some() {
            // Называем причину отказа вместо тихого подлога жеста.
            return Err(GestureError::AlreadyOpen);
        }
        // Начало жеста само по себе документ не меняет.
        self.gesture = Some(OpenGesture::begin(place, &self.confirmed));
        Ok(())
    }

    // Подтверждаем жест: весь предпросмотр становится одной записью истории.
    pub fn commit_gesture(&mut self) -> GestureOutcome {
        // Забираем жест у контроллера: дальше он закрыт.
        let Some(gesture) = self.gesture.take() else {
            // Подтверждать нечего: сигнал пришёл от устаревшего кадра.
            return GestureOutcome::AlreadyClosed;
        };
        if let Some(cause) = gesture.lost().cloned() {
            self.confirmed.give_back_numbers(gesture.into_numbers());
            return GestureOutcome::Lost(cause);
        }
        // Нажали и не повели, либо увели и вернули: отменять потом было бы нечего.
        if !gesture.has_moved() || *gesture.shown() == self.confirmed {
            self.confirmed.give_back_numbers(gesture.into_numbers());
            return GestureOutcome::NothingChanged;
        }
        let place = gesture.place();
        // Номера созданного жест держал сам, поэтому повторять его незачем: занять могли только то, что взяла уборка.
        let document = loop {
            let mut document = gesture.shown().clone();
            let tidied = tidy_after(&mut document, place, &self.confirmed, &self.knowledge);
            if let Err(cause) = tidied {
                self.confirmed.give_back_numbers(gesture.into_numbers());
                self.savepoint.refresh(&self.confirmed);
                return GestureOutcome::Lost(cause);
            }
            if document.confirm_numbers().is_ok() {
                break document;
            }
        };
        let change = gesture.take_description();
        let outcome = self.confirm(place, Edited { document, change }, Entry::Own);
        // Жест — законченное действие: дальнейший набор текста начнёт свою запись.
        self.typing = false;
        GestureOutcome::Committed(outcome)
    }

    // Отменяем жест: его снимок выбрасывается, подтверждённый документ лежал рядом нетронутым.
    pub fn cancel_gesture(&mut self) -> GestureOutcome {
        // Забираем жест у контроллера: дальше он закрыт.
        let Some(gesture) = self.gesture.take() else {
            // Отменять нечего: сигнал пришёл от устаревшего кадра.
            return GestureOutcome::AlreadyClosed;
        };
        let has_moved = gesture.has_moved();
        self.confirmed.give_back_numbers(gesture.into_numbers());
        // Жест без изменений отмены не требует: документ и так стоит на месте.
        if !has_moved {
            return GestureOutcome::NothingChanged;
        }
        // Пересчитываем признак несохранённых изменений от вернувшегося содержимого.
        self.savepoint.refresh(&self.confirmed);
        // Отменённый жест не оставил записи: история осталась прежней.
        GestureOutcome::Cancelled
    }

    // Открыт ли жест прямо сейчас.
    pub const fn gesture_active(&self) -> bool {
        // Интерфейс по этому признаку гасит кнопки истории и следит за отпусканием мыши.
        self.gesture.is_some()
    }

    // Отменяем последнее изменение.
    pub fn undo(&mut self) -> Result<HistoryOutcome, HistoryError> {
        self.step_through_history(History::undo)
    }

    // Повторяем отменённое изменение.
    pub fn redo(&mut self) -> Result<HistoryOutcome, HistoryError> {
        self.step_through_history(History::redo)
    }

    fn step_through_history(
        &mut self,
        step: impl FnOnce(&mut History) -> Option<HistorySnapshot>,
    ) -> Result<HistoryOutcome, HistoryError> {
        self.typing = false;
        // Пока жест открыт, шагать некуда: предпросмотр ещё не стал записью истории.
        if self.gesture.is_some() {
            // Называем причину отказа: интерфейс объяснит её словами.
            return Err(HistoryError::GestureOpen);
        }
        Ok(match step(&mut self.history) {
            Some(snapshot) => HistoryOutcome::Restored(self.restore(snapshot)),
            // Дальше записей нет: история осталась прежней.
            None => HistoryOutcome::NothingToDo,
        })
    }

    // Заменяем живой документ состоянием из истории.
    fn restore(&mut self, snapshot: HistorySnapshot) -> CommandOutcome {
        let before = mem::replace(&mut self.confirmed, snapshot.document);
        // Ревизия растёт вперёд, а не откатывается: превью не должно принять старый расчёт за свежий.
        self.revision = self.revision.advanced();
        // Признак несохранённых изменений считается от вернувшегося содержимого:
        // отмена обратно к сохранённому состоянию снова даёт чистый документ.
        self.savepoint.refresh(&self.confirmed);
        // Описываем, какое изменение отменено (или повторено) и где его делали.
        let after = self.confirmed.clone();
        let snapshots = Snapshots { before, after };
        CommandOutcome::new(self.revision, snapshot.place, snapshot.change, snapshots)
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
        Some(self.savepoint.begin_write(&self.confirmed, identity))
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
        if self.savepoint.is_write_pending() || self.savepoint.is_in_file(&self.confirmed) {
            return None;
        }
        let identity = self.savepoint.identity();
        Some(self.savepoint.begin_write(&self.confirmed, identity))
    }

    // Применяем успешную запись: эталоном становится именно записанный снимок.
    pub fn complete_save(&mut self, ticket: SaveTicket, written_at: SystemTime) -> bool {
        // Если документ ушёл вперёд во время записи, он останется несохранённым.
        self.savepoint.complete_write(
            ticket,
            written_at,
            seen_in(self.gesture.as_ref(), &self.confirmed),
        )
    }

    // Применяем отказ записи: документ остаётся несохранённым.
    pub fn fail_save(&mut self, ticket: SaveTicket) -> bool {
        // Отказ относится только к своей записи: чужой ответ ничего не меняет.
        self.savepoint
            .fail_write(ticket, seen_in(self.gesture.as_ref(), &self.confirmed))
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
        document.stand_back();
        if matches!(origin, DocumentOrigin::File { .. }) {
            document.remove_all_empty_tracks();
        }
        document.adopt_numbers();
        document.tie_together(&Knowledge::default());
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
        self.confirmed = document;
        // Номера материалов в другом проекте свои: прежние ответы к нему не относятся.
        self.knowledge = self.knowledge.for_another_project();
        // Ревизия растёт, а не начинается сначала: превью не примет снимок старого проекта за новый.
        self.revision = self.revision.advanced();
        // Возвращаем ревизию, на которой стоит открытый документ.
        self.revision
    }
}

fn under_the_hand(
    place: Place,
    knowledge: &Knowledge,
) -> impl Fn(&mut Project, EditorCommand) -> Result<DocumentChange, CommandError> {
    move |document, command| carry_out_in_hand(document, place, command, knowledge)
}

/// Документ, каким его видит ведущий рукой. Отдельная функция, а не метод: точка сохранения меняется, пока документ
/// только читают.
fn seen_in<'a>(gesture: Option<&'a OpenGesture>, confirmed: &'a Project) -> &'a Project {
    gesture.map_or(confirmed, OpenGesture::shown)
}
