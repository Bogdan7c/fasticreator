//! Контрольная точка сохранения: состояние, с которым сравнивается документ.
//!
//! Признак «есть несохранённые изменения» считается сравнением содержимого документа
//! с эталоном (`Project: PartialEq`), а не сравнением счётчиков ревизий: счётчик говорит лишь
//! «что-то менялось», но не «документ отличается от сохранённого». Поэтому отмена правок
//! обратно к сохранённому состоянию снова даёт чистый документ, а новое изменение после
//! отмены — грязный, хотя ревизия в обоих случаях только росла.
//!
//! Запись на диск идёт отдельно от документа и занимает время. Поэтому точка хранит снимок,
//! который сейчас записывается: эталоном становится именно он, а не текущий документ.
//! Если во время записи документ ушёл вперёд, после ответа он снова покажет несохранённые
//! изменения — состояние врать не должно. Результат прежней записи (или записи прежнего
//! проекта) узнаётся по метке и не применяется.
//!
//! Сравнивают только подтверждённый документ: о вещи, которую ещё тянут, «не сохранено» говорить рано.
//! Сравнение стоит один проход по документу и выполняется, только когда вышла новая версия (правка, подтверждение
//! жеста, Undo/Redo) или пришёл ответ записи, а не каждый кадр.

// Импортируем разделяемое владение: один снимок уходит в запись и остаётся эталоном.
use std::sync::Arc;
// Импортируем системное время: время сохранения приходит от успешной записи.
use std::time::SystemTime;

// Импортируем документ проекта: эталон — это его снимок.
use super::foreseen::{IsSaved, Saved};
use crate::model::identity::ProjectIdentity;
use crate::model::project::Project;

// Метка записи: связывает запрос на сохранение с его результатом.
// Нужна, чтобы запоздалый ответ прежней записи не отметил сохранённым более свежий документ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SaveTicket(u64);

// Откуда пришёл документ: от этого зависит состояние сохранности и время записи.
// Различие важное: новый проект файла не имеет, а прочитанный файл имеет его по определению.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentOrigin {
    // Новый проект: файла ещё нет.
    New,
    /// Спасённая работа: документ есть, а своего файла у него нет, и терять его нельзя с первой же минуты.
    Rescued,
    // Прочитанный файл: время последней записи известно, если его удалось прочитать.
    File {
        // Время последней записи файла.
        written_at: Option<SystemTime>,
        /// Личность, записанная в файле.
        identity: Option<ProjectIdentity>,
    },
}

/// В какой файл пишут проект.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveTarget {
    /// В свой: первый или прежний.
    OwnFile,
    /// В другой. Прежний файл остаётся где был, поэтому новый — уже отдельный проект, и помнит, от кого он.
    OtherFile,
}

// Снимок документа, который сейчас записывается на диск.
#[derive(Debug, Clone)]
struct PendingWrite {
    // Метка записи: по ней узнаётся результат.
    ticket: SaveTicket,
    // Снимок документа: он станет эталоном только после успешной записи.
    snapshot: Arc<Project>,
    /// С этой личностью проект ушёл в файл: своей она станет вместе с ним.
    identity: Option<ProjectIdentity>,
    numbers: u64,
}

// Начатая запись: метка и снимок документа, который уходит в файл.
// Метку получает исполнитель записи и возвращает её вместе с ответом.
#[derive(Debug, Clone, PartialEq)]
pub struct SaveBegin {
    // Метка этой записи.
    pub ticket: SaveTicket,
    // Снимок документа: его записывает исполнитель и он же станет эталоном.
    pub snapshot: Arc<Project>,
    /// Личность, с которой проект записывают.
    pub identity: Option<ProjectIdentity>,
}

#[derive(Debug, Clone, Copy)]
struct PendingCount {
    ticket: SaveTicket,
    reached: u64,
}

/// Просьба дописать в файл проекта, до какого номера дошёл счёт.
#[derive(Debug, Clone)]
pub struct CountBegin {
    pub ticket: SaveTicket,
    /// Документ, который лежит в файле. Окажется там другое — трогать файл нельзя.
    pub in_file: Arc<Project>,
    pub reached: u64,
}

/// Что дописывают в файл сами, без просьбы человека.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutosaveScope {
    /// Всё, чего в файле ещё нет.
    Everything,
    /// Один счёт номеров: с проектом расстаются, и работа человека в файле уже лежит.
    Counter,
}

/// Что именно пора записать.
#[derive(Debug, Clone)]
pub enum AutosaveBegin {
    Project(SaveBegin),
    Counter(CountBegin),
}

// Контрольная точка сохранения и кэш признака «есть несохранённые изменения».
#[derive(Debug, Clone)]
pub struct SavePoint {
    // Эталон: содержимое последней успешной записи.
    // Для документа без файла это состояние, с которым сравнивается текущий документ.
    baseline: Arc<Project>,
    // Есть ли у документа файл: записан в этой сессии или прочитан из файла.
    written: bool,
    /// Работы нет в своём файле, с чем бы документ ни совпал: её спасли копией и файла у неё ещё нет, или в файле теперь чужое, или его самого не стало. Пока её не записали, она не сохранена.
    is_nowhere: bool,
    // Кэш сравнения: текущий документ отличается от эталона.
    dirty: bool,
    /// Сверен ли документ с файлом. Нет — признак выше стоит на всякий случай, и сверка ждёт своей очереди.
    is_compared: bool,
    // Время последней успешной записи: у открытого файла — время самого файла.
    saved_at: Option<SystemTime>,
    // Запись, которая идёт прямо сейчас.
    pending: Option<PendingWrite>,
    // Последняя попытка записи не удалась, и файл не содержит текущий документ.
    failed: bool,
    // Следующая метка записи.
    next_ticket: u64,
    /// Личность проекта. Лежит у файла, а не в документе: отмена вернула бы чужую после Save As.
    identity: Option<ProjectIdentity>,
    /// До какого номера счёт объектов дошёл в файле. Содержимым документа он не считается.
    numbers: u64,
    /// Счёт, который дописывают в файл отдельно от документа. Человек этой записи не просил и о ней не узнаёт.
    counting: Option<PendingCount>,
    /// До какого номера счёт дописать не вышло. Пока он не ушёл дальше, пробовать снова незачем.
    refused: u64,
}

// Реализация контрольной точки: эталон, отметка сохранения и пересчёт признака.
impl SavePoint {
    // Открываем точку над новым документом: файла ещё нет.
    pub fn new(document: &Project) -> Self {
        // Собираем точку, у которой нет ни файла, ни времени записи.
        Self {
            // Снимок эталона делается один раз на загрузку проекта.
            baseline: Arc::new(document.clone()),
            // Файла ещё нет: состояние «никогда не сохранялся».
            written: false,
            is_nowhere: false,
            // Правок ещё не было.
            dirty: false,
            is_compared: true,
            // Времени сохранения нет: сохранять было нечего.
            saved_at: None,
            // Записи сейчас не идут.
            pending: None,
            // Отказов ещё не было.
            failed: false,
            // Первая метка записи — нулевая.
            next_ticket: 0,
            identity: None,
            numbers: document.free_number(),
            counting: None,
            refused: 0,
        }
    }

    /// Открывает точку над спасённой работой: файла у неё нет, а сохранять есть что. Правки и отмены этого не меняют: «таким его открыли» ещё не
    /// значит «он сохранён».
    pub fn rescued(document: &Project) -> Self {
        Self {
            is_nowhere: true,
            dirty: true,
            ..Self::new(document)
        }
    }

    // Открываем точку над документом, прочитанным из файла.
    pub fn from_file(document: &Project, written_at: Option<SystemTime>) -> Self {
        // Собираем точку, у которой файл уже есть.
        Self {
            // Эталон — содержимое прочитанного файла.
            baseline: Arc::new(document.clone()),
            // Документ пришёл из файла: файл у него есть.
            written: true,
            is_nowhere: false,
            // Прочитанный документ совпадает с файлом по определению.
            dirty: false,
            is_compared: true,
            // Время записи берётся у файла: выдумывать его нельзя, а отсутствие допустимо.
            saved_at: written_at,
            // Записи сейчас не идут.
            pending: None,
            // Отказов ещё не было.
            failed: false,
            // Первая метка записи — нулевая.
            next_ticket: 0,
            identity: None,
            numbers: document.free_number(),
            counting: None,
            refused: 0,
        }
    }

    /// Метки записи идут дальше, чем у прежнего проекта: иначе запоздавший ответ его записи подтвердил бы запись этого.
    #[must_use]
    pub(crate) fn numbered_after(self, previous: &Self) -> Self {
        Self {
            next_ticket: previous.next_ticket,
            ..self
        }
    }

    pub const fn identity(&self) -> Option<ProjectIdentity> {
        self.identity
    }

    pub(crate) const fn set_identity(&mut self, identity: Option<ProjectIdentity>) {
        self.identity = identity;
    }

    /// Есть ли у проекта файл.
    pub(crate) const fn has_file(&self) -> bool {
        self.written
    }

    #[expect(
        clippy::expect_used,
        reason = "счётчик u64 правками не исчерпать, а молчать о повторе номера нельзя"
    )]
    fn take_ticket(&mut self) -> SaveTicket {
        let ticket = SaveTicket(self.next_ticket);
        self.next_ticket = self
            .next_ticket
            .checked_add(1)
            .expect("счётчик меток записи проекта исчерпан");
        ticket
    }

    // Начинаем запись снимка документа.
    // Возвращаем метку записи и сам снимок: его получает исполнитель записи.
    pub(crate) fn begin_write(
        &mut self,
        document: &Project,
        // Личность, с которой проект ляжет в файл: своей она станет вместе с ним.
        identity: Option<ProjectIdentity>,
    ) -> SaveBegin {
        // Снимок делается один раз: он же станет эталоном после успешной записи.
        let snapshot = Arc::new(document.clone());
        // Выдаём метку этой записи.
        let ticket = self.take_ticket();
        // Запоминаем, какой снимок сейчас уходит в файл.
        self.pending = Some(PendingWrite {
            // Метка этой записи.
            ticket,
            // Пишут снимок позже, и счёт к тому времени мог уйти дальше: в файле окажется не меньше этого.
            numbers: snapshot.free_number(),
            // Снимок, который станет эталоном после успеха.
            snapshot: Arc::clone(&snapshot),
            identity,
        });
        // Новая попытка снимает прошлый отказ: он относился к прежней записи.
        self.failed = false;
        // Отдаём метку и снимок исполнителю записи.
        SaveBegin {
            ticket,
            snapshot,
            identity,
        }
    }

    // Завершаем запись успехом: эталоном становится записанный снимок.
    // Возвращаем признак того, что результат относился к текущей записи.
    pub(crate) fn complete_write(
        &mut self,
        // Метка записи, которую подтверждает исполнитель.
        ticket: SaveTicket,
        // Время успешной записи: его сообщает исполнитель.
        written_at: SystemTime,
        // Текущий документ: по нему пересчитывается признак несохранённых изменений.
        document: &Project,
    ) -> bool {
        let is_own = self.accept_write(ticket, written_at);
        if is_own {
            self.refresh_knowing(document, None);
        }
        is_own
    }

    /// Файл записан. Что в нём теперь не то же, что в документе, ещё предстоит узнать.
    fn accept_write(&mut self, ticket: SaveTicket, written_at: SystemTime) -> bool {
        // Время сохранения прежнее: человек сохранял раньше, а дописали сами.
        if let Some(counting) = self.take_count(ticket) {
            self.numbers = counting.reached.max(self.numbers);
            return true;
        }
        // Забираем запись только с той же меткой: ответ прежней записи игнорируется.
        let Some(pending) = self.take_pending(ticket) else {
            // Запись не найдена: результат устарел и ни на что не влияет.
            return false;
        };
        // Эталон — именно записанный снимок, а не текущий документ:
        // правки, сделанные во время записи, не должны стать «сохранёнными».
        self.baseline = pending.snapshot;
        self.identity = pending.identity;
        self.numbers = pending.numbers;
        // Файл теперь содержит содержимое проекта.
        self.written = true;
        // Время сохранения приходит от успешной записи, а не от часов отрисовки.
        self.saved_at = Some(written_at);
        // Прежний отказ больше не действует: запись удалась.
        self.failed = false;
        self.is_nowhere = false;
        // Результат применён.
        true
    }

    // Завершаем запись отказом: документ остаётся несохранённым, причина видна состоянием.
    pub(crate) fn fail_write(
        &mut self,
        // Метка записи, по которой пришёл отказ.
        ticket: SaveTicket,
        // Текущий документ: по нему пересчитывается признак несохранённых изменений.
        document: &Project,
    ) -> bool {
        // Работа человека в файле, и отказ его не касается.
        if let Some(counting) = self.take_count(ticket) {
            self.refused = counting.reached.max(self.refused);
            return true;
        }
        // Забираем запись только с той же меткой: ответ прежней записи игнорируется.
        let Some(_pending) = self.take_pending(ticket) else {
            // Запись не найдена: отказ устарел и ни на что не влияет.
            return false;
        };
        // Запоминаем, что файл не содержит текущий документ.
        self.failed = true;
        // Проверяем содержимое заново: во время записи документ мог измениться.
        self.refresh_knowing(document, None);
        // Результат применён.
        true
    }

    /// На диске увидели, что в файле этой работы больше нет. «Сохранено» значит «лежит в файле сейчас», а не «когда-то записали», поэтому дальше она не сохранена, даже если её не правили.
    /// Ответ — было ли это новостью.
    pub(crate) const fn leaves_its_file(&mut self) -> bool {
        let is_news = self.written && !self.is_nowhere;
        if is_news {
            self.is_nowhere = true;
            (self.dirty, self.is_compared) = (true, true);
        }
        is_news
    }

    /// Чужую запись отменили: в файле снова лежит то, что в нём оставили. Отличается ли от этого документ, сверят, как после всякой записи.
    pub(crate) fn returns_to_its_file(&mut self, document: &Project) {
        if self.written && std::mem::take(&mut self.is_nowhere) {
            self.refresh_knowing(document, None);
        }
    }

    // Пересчитываем признак «есть несохранённые изменения» после перехода документа.
    #[cfg(test)]
    pub(crate) fn refresh(&mut self, document: &Project) {
        let known = self.saved().compare(document);
        self.refresh_knowing(document, Some(&known));
    }

    /// То же, но сверять документы здесь не станут: это обход. Ответ приносят готовым, а нет его или он о другом файле —
    /// документ пока считают несохранённым, и [`Self::waiting_to_compare`] попросит сверить.
    pub(super) fn refresh_knowing(&mut self, document: &Project, known: Option<&IsSaved>) {
        if self.is_nowhere {
            // Сверять не с чем: в файле её нет.
            (self.dirty, self.is_compared) = (true, true);
            return;
        }
        let known = known.and_then(|known| known.about(&self.baseline));
        let known = known.or_else(|| document.is_same(&self.baseline).then_some(true));
        self.dirty = known != Some(true);
        self.is_compared = known.is_some();
    }

    /// Файл, с которым документ ещё не сверяли.
    pub(super) fn waiting_to_compare(&self) -> Option<Saved> {
        (!self.is_compared).then(|| self.saved())
    }

    pub(crate) const fn is_compared(&self) -> bool {
        self.is_compared
    }

    /// Отличается ли документ от записанного, что бы сейчас ни происходило с самим файлом.
    pub(crate) const fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub(super) fn saved(&self) -> Saved {
        Saved(Arc::clone(&self.baseline))
    }

    /// Документ, который сейчас пишут.
    pub(super) fn being_written(&self) -> Option<Arc<Project>> {
        let pending = self.pending.as_ref()?;
        Some(Arc::clone(&pending.snapshot))
    }

    /// Документ, который лежит в файле. `None` — файла ещё нет.
    pub(crate) fn in_file(&self) -> Option<&Arc<Project>> {
        self.written.then_some(&self.baseline)
    }

    /// Ушёл ли счёт номеров дальше, чем записано. Объект завели и отменили: содержимое прежнее, а номер уже видели
    /// клиенты, и после открытия файла он не должен достаться другому. Человеку об этом знать незачем.
    pub(crate) fn has_unkept_numbers(&self, document: &Project) -> bool {
        self.written && document.free_number() > self.numbers.max(self.refused)
    }

    /// Начинает дописывать счёт. `None` — дописывать нечего, файл уже пишут или в документе есть несохранённое: счёт уйдёт
    /// вместе с ним.
    pub(crate) fn begin_count(&mut self, document: &Project) -> Option<CountBegin> {
        let is_busy = self.pending.is_some() || self.counting.is_some();
        if is_busy || self.dirty || !self.has_unkept_numbers(document) {
            return None;
        }
        let ticket = self.take_ticket();
        let reached = document.free_number();
        self.counting = Some(PendingCount { ticket, reached });
        Some(CountBegin {
            ticket,
            in_file: Arc::clone(&self.baseline),
            reached,
        })
    }

    fn take_count(&mut self, ticket: SaveTicket) -> Option<PendingCount> {
        self.counting.take_if(|counting| counting.ticket == ticket)
    }

    /// Дописывают ли счёт прямо сейчас.
    pub(crate) const fn is_counting(&self) -> bool {
        self.counting.is_some()
    }

    /// Лежит ли в файле ровно нынешний документ.
    pub(crate) const fn is_up_to_date(&self) -> bool {
        self.written && !self.dirty
    }

    // Состояние сохранности для интерфейса: шапка показывает его словами.
    pub fn state(&self) -> SaveState {
        // Сначала проверяем идущую запись: это самое свежее событие.
        if self.pending.is_some() {
            return SaveState::Saving;
        }
        // Файл содержит ровно то, что написано в документе.
        let file_is_current = self.written && !self.dirty;
        // Отказ записи показывается, пока файл не содержит текущий документ.
        if self.failed && !file_is_current {
            return SaveState::SaveFailed;
        }
        // Правки есть: документ отличается от эталона.
        if self.dirty {
            return SaveState::Dirty;
        }
        // Правок нет, и файл уже содержит этот документ.
        if self.written {
            return SaveState::Saved;
        }
        // Правок нет, но документ ещё ни разу не записывали.
        SaveState::NeverSaved
    }

    // Отдаём время последней успешной записи.
    pub fn saved_at(&self) -> Option<SystemTime> {
        // Время может отсутствовать: у только что прочитанного файла его не всегда видно.
        self.saved_at
    }

    // Идёт ли запись прямо сейчас.
    pub fn is_write_pending(&self) -> bool {
        // Пока запись идёт, вторую запускать нельзя.
        self.pending.is_some()
    }

    // Забираем запись с нужной меткой, если она совпала.
    fn take_pending(&mut self, ticket: SaveTicket) -> Option<PendingWrite> {
        // Метка обязана совпасть с той, что ждёт ответа.
        let pending = self.pending.as_ref()?;
        // Ответ прежней записи не должен менять состояние текущей.
        if pending.ticket != ticket {
            return None;
        }
        // Запись закрывается: ответ пришёл именно на неё.
        self.pending.take()
    }
}

// Состояние сохранности документа для интерфейса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveState {
    // Проекта ещё не записывали: файла нет.
    NeverSaved,
    // Документ отличается от содержимого файла.
    Dirty,
    // Запись идёт прямо сейчас: результат придёт от исполнителя.
    Saving,
    // Документ совпадает с последней успешной записью файла.
    Saved,
    // Последняя запись не удалась, и файл не содержит текущий документ.
    SaveFailed,
}

// Тесты контрольной точки: состояния, отметка записи и запоздалые ответы.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем настройки проекта для пустого документа.
    use crate::model::settings::ProjectSettings;
    // Импортируем вид дорожки для правки документа.
    use crate::model::project::TrackKind;

    // Готовим пустой документ.
    fn empty_project() -> Project {
        // Собираем документ без дорожек.
        Project::new(ProjectSettings::default())
    }

    // Проверяем начальное состояние: файла нет.
    #[test]
    // Тест состояния без файла.
    fn new_document_is_never_saved() {
        // Открываем точку над новым документом.
        let point = SavePoint::new(&empty_project());
        // Файла ещё нет.
        assert_eq!(point.state(), SaveState::NeverSaved);
        // Времени сохранения тоже нет.
        assert_eq!(point.saved_at(), None);
    }

    // Проверяем, что прочитанный файл даёт состояние «сохранён» с временем файла.
    #[test]
    // Тест состояния после открытия файла.
    fn opened_document_is_saved_with_file_time() {
        // Задаём время записи файла.
        let written_at = SystemTime::UNIX_EPOCH;
        // Открываем точку над документом из файла.
        let point = SavePoint::from_file(&empty_project(), Some(written_at));
        // Документ совпадает с файлом.
        assert_eq!(point.state(), SaveState::Saved);
        // Время взято у файла.
        assert_eq!(point.saved_at(), Some(written_at));
    }

    /// Спасённая работа лежит в копии, а не в файле. С чем бы она ни совпала — с тем, как её открыли, или с пустым проектом, — сохранённой её делает
    /// только запись.
    #[test]
    fn rescued_work_is_saved_only_by_a_write() {
        let mut document = empty_project();
        let mut point = SavePoint::rescued(&document);
        assert_eq!(point.state(), SaveState::Dirty);
        point.refresh(&document);
        assert_eq!(point.state(), SaveState::Dirty);
        assert!(point.waiting_to_compare().is_none(), "сверять не с чем");
        let begin = point.begin_write(&document, None);
        assert!(point.fail_write(begin.ticket, &document));
        assert_eq!(point.state(), SaveState::SaveFailed);
        let begin = point.begin_write(&document, None);
        assert!(point.complete_write(begin.ticket, SystemTime::UNIX_EPOCH, &document));
        assert_eq!(point.state(), SaveState::Saved);
        document.add_track(TrackKind::Video, "V1");
        point.refresh(&document);
        assert_eq!(point.state(), SaveState::Dirty);
    }

    // Проверяем, что запись отмечает сохранённым именно записанный снимок.
    #[test]
    // Тест успешной записи.
    fn successful_write_marks_the_written_snapshot() {
        // Открываем точку над новым документом.
        let mut point = SavePoint::new(&empty_project());
        // Документ, который уйдёт в файл.
        let document = empty_project();
        // Начинаем запись.
        let begin = point.begin_write(&document, None);
        // Пока запись идёт, состояние честно говорит об этом.
        assert_eq!(point.state(), SaveState::Saving);
        // Снимок, ушедший исполнителю, совпадает с записанным документом.
        assert_eq!(begin.snapshot.as_ref(), &document);
        // Запись заканчивается успехом в известное время.
        let written_at = SystemTime::UNIX_EPOCH;
        assert!(point.complete_write(begin.ticket, written_at, &document));
        // Документ совпадает с файлом.
        assert_eq!(point.state(), SaveState::Saved);
        // Время сохранения пришло от записи.
        assert_eq!(point.saved_at(), Some(written_at));
    }

    // Проверяем, что правка во время записи не становится сохранённой.
    #[test]
    // Тест правки во время записи.
    fn edits_during_write_stay_dirty() {
        // Открываем точку над пустым документом.
        let mut point = SavePoint::new(&empty_project());
        // Документ, который уходит в файл.
        let written = empty_project();
        // Начинаем запись.
        let begin = point.begin_write(&written, None);
        // Пока запись идёт, документ успевает измениться.
        let mut current = written.clone();
        // Добавляем дорожку: документ ушёл вперёд записанного снимка.
        current.add_track(TrackKind::Audio, "A1");
        // Проверяем признак от нового документа.
        point.refresh(&current);
        // Запись завершается успехом.
        assert!(point.complete_write(begin.ticket, SystemTime::UNIX_EPOCH, &current));
        // Документ новее записанного снимка: состояние остаётся «есть несохранённые изменения».
        assert_eq!(point.state(), SaveState::Dirty);
    }

    /// Файл подменили или удалили. Документ прежний, но сохранённым он больше не зовётся, сколько его ни правь и ни отменяй, пока его не запишут заново.
    #[test]
    fn work_that_left_its_file_is_not_saved() {
        let document = empty_project();
        let mut point = SavePoint::from_file(&document, None);
        assert_eq!(point.state(), SaveState::Saved);
        assert!(point.leaves_its_file() && !point.leaves_its_file());
        assert_eq!(point.state(), SaveState::Dirty);
        point.refresh(&document);
        assert_eq!(point.state(), SaveState::Dirty, "отмена файла не вернёт");
        point.returns_to_its_file(&document);
        assert_eq!(point.state(), SaveState::Saved, "чужую запись отменили");
        assert!(point.leaves_its_file());
        assert!(point.begin_count(&document).is_none());
        let begin = point.begin_write(&document, None);
        assert!(point.complete_write(begin.ticket, SystemTime::UNIX_EPOCH, &document));
        assert_eq!(point.state(), SaveState::Saved);
        // А файла, которого и не было, не теряют.
        assert!(!SavePoint::new(&document).leaves_its_file());
    }

    // Проверяем, что ответ прежней записи не трогает состояние текущей.
    #[test]
    // Тест запоздалого ответа.
    fn stale_completion_is_ignored() {
        // Открываем точку над пустым документом.
        let mut point = SavePoint::new(&empty_project());
        // Первая запись началась: её метка запомнена.
        let stale = point.begin_write(&empty_project(), None).ticket;
        // Вторая запись начинается поверх первой: так бывает после открытия другого проекта.
        let current = empty_project();
        // Начинаем запись текущего документа.
        let ticket = point.begin_write(&current, None).ticket;
        // Ответ прежней записи не применяется.
        assert!(!point.complete_write(stale, SystemTime::UNIX_EPOCH, &current));
        // Состояние осталось «идёт запись».
        assert_eq!(point.state(), SaveState::Saving);
        // Ответ текущей записи применяется.
        assert!(point.complete_write(ticket, SystemTime::UNIX_EPOCH, &current));
        // Документ сохранён.
        assert_eq!(point.state(), SaveState::Saved);
    }

    // Проверяем, что отказ записи виден состоянием, а правки никуда не деваются.
    #[test]
    // Тест отказа записи.
    fn failed_write_is_visible() {
        // Открываем точку над новым документом.
        let mut point = SavePoint::new(&empty_project());
        // Документ с правкой: сохранять есть что.
        let mut document = empty_project();
        // Добавляем дорожку.
        document.add_track(TrackKind::Video, "V1");
        // Пересчитываем признак от нового содержимого.
        point.refresh(&document);
        // Начинаем запись и получаем отказ.
        let begin = point.begin_write(&document, None);
        // Отказ приходит от исполнителя.
        assert!(point.fail_write(begin.ticket, &document));
        // Состояние говорит об отказе.
        assert_eq!(point.state(), SaveState::SaveFailed);
        // Времени сохранения нет: запись не удалась.
        assert_eq!(point.saved_at(), None);
    }

    // Проверяем, что возврат к записанному состоянию снова даёт «сохранён».
    #[test]
    // Тест возврата к сохранённому состоянию.
    fn returning_to_written_content_is_saved_again() {
        // Открываем точку над новым документом.
        let mut point = SavePoint::new(&empty_project());
        // Документ с правкой: одна дорожка.
        let mut document = empty_project();
        // Добавляем дорожку в документ.
        document.add_track(TrackKind::Video, "V1");
        // Записываем документ с дорожкой.
        let begin = point.begin_write(&document, None);
        // Успешная запись: эталон — снимок с дорожкой.
        assert!(point.complete_write(begin.ticket, SystemTime::UNIX_EPOCH, &document));
        // Документ совпадает с файлом.
        assert_eq!(point.state(), SaveState::Saved);
        // Снимок записан вместе с дорожкой.
        assert_eq!(begin.snapshot.tracks().len(), 1);
        // Документ меняется: добавляем ещё одну дорожку.
        let mut changed = document.clone();
        // Вторая дорожка уводит документ от содержимого файла.
        changed.add_track(TrackKind::Audio, "A1");
        // Проверяем признак от изменённого документа.
        point.refresh(&changed);
        // Есть несохранённые изменения.
        assert_eq!(point.state(), SaveState::Dirty);
        // Возврат к содержимому файла снова даёт «сохранён»: сравнение идёт по содержимому.
        point.refresh(&document);
        // Правок относительно файла нет.
        assert_eq!(point.state(), SaveState::Saved);
    }
}
