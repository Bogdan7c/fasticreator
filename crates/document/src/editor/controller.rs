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
//! - контрольная точка [`SavePoint`] говорит, отличается ли подтверждённый документ от сохранённого.
//!
//! Авторов у документа может быть несколько ([`Author`]): у каждого своя отмена, свой жест и свой набор текста, а документ,
//! история и версии общие. Методы без автора — для окна, [`Author::OWNER`]; у остальных клиентов есть такие же с подписью.
//!
//! | Где | Что |
//! | --- | --- |
//! | `controller.rs` | Команды, выпуск версии, открытие другого проекта |
//! | [`aside`] | Правка, которую готовят в стороне от прежней версии |
//! | [`gestures`] | Жесты, по одному на автора |
//! | [`saving`] | Запись в файл |
//! | [`steps`] | Отмена и повтор |
mod aside;
mod gestures;
mod saving;
mod steps;

use super::{
    Basis, CommandOutcome, DocumentRevision,
    author::{Author, Signature},
    command::EditorCommand,
    error::CommandError,
    gesture::OpenGesture,
    history::{History, HistoryLimits, HistorySize, Published},
    outcome::Snapshots,
    publish::{Edited, Prepared},
    rebase::Hand,
    savepoint::{DocumentOrigin, SavePoint},
    versions::{Version, Versions},
    weights::Memory,
};
use crate::model::{
    dispute::Claims,
    identity::{IdentitySource, ProjectIdentity},
    knowledge::Knowledge,
    project::{Place, Project},
};
use std::collections::{BTreeMap, BTreeSet};

// Владелец документа проекта: хранит его, применяет команды и ведёт историю правок.
#[derive(Debug)]
pub struct EditorController {
    /// Подтверждённый документ: он же стоит под курсором истории. Незаконченный жест в него не входит.
    confirmed: Project,
    // Ревизия документа: растёт только на настоящем изменении и никогда не откатывается назад.
    revision: DocumentRevision,
    // История правок: состояния документа для Undo и Redo.
    history: History,
    /// Последние версии документа и что каждая записала.
    versions: Versions,
    /// Сколько памяти держат история и версии вместе.
    memory: Memory,
    /// Открытые жесты со своими снимками, по одному на автора. Друг друга они не видят.
    gestures: BTreeMap<Author, OpenGesture>,
    /// Сколько жестов уже открывали: по этому числу жест узнают.
    gestures_begun: u64,
    /// Кто сейчас набирает текст: следующая его буква продолжает последнюю запись истории.
    typing: BTreeSet<Author>,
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
        let mut memory = Memory::default();
        // История и контрольная точка начинаются от одного и того же состояния документа.
        Self {
            // Документ открывается на первой записи истории.
            history: History::new(&document, limits, &mut memory),
            versions: Versions::new(&document, DocumentRevision::INITIAL),
            memory,
            // Точка сохранения берёт эталоном загруженный документ.
            savepoint: SavePoint::new(&document),
            // Документ проекта.
            confirmed: document,
            // До первой команды документ стоит на начальной ревизии.
            revision: DocumentRevision::INITIAL,
            gestures: BTreeMap::new(),
            gestures_begun: 0,
            typing: BTreeSet::new(),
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
        self.document_for(Author::OWNER)
    }

    /// Документ, каким его видит этот автор: вместе с его жестом, но без чужих.
    pub fn document_for(&self, author: Author) -> &Project {
        let gesture = self.gestures.get(&author);
        gesture.map_or(&self.confirmed, OpenGesture::shown)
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
        let gesture = self.gestures.get(&Author::OWNER);
        gesture.map_or(&self.confirmed, OpenGesture::base)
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
        self.finish_typing_by(Author::OWNER);
    }

    pub fn finish_typing_by(&mut self, author: Author) {
        self.typing.remove(&author);
    }

    // Применяем команду к документу и описываем произошедшее.
    // Отказ не оставляет частичных изменений: документ либо меняется целиком, либо не меняется.
    // Пока открыт жест, команда в его месте входит в этот жест и отдельной записи истории не создаёт.
    pub fn apply(
        &mut self,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        self.apply_by(&Signature::OWNER, place, command)
    }

    /// То же от имени другого клиента. Команда входит в жест, только если жест его же.
    pub fn apply_by(
        &mut self,
        signature: &Signature,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let gesture = self.gestures.get_mut(&signature.author);
        let Some(gesture) = gesture.filter(|open| open.place() == place) else {
            return self.apply_beside_gesture_by(signature, place, command);
        };
        let before = gesture.shown().clone();
        let knowledge = &self.knowledge;
        let change = gesture.step(command, Hand { place, knowledge })?;
        let after = gesture.shown().clone();
        let snapshots = Snapshots { before, after };
        Ok(CommandOutcome::new(self.revision, place, change, snapshots))
    }

    /// Применяет правку, которую делает не рука, держащая жест: файл разобрался, служба ответила.
    ///
    /// Правка сразу становится своей записью истории, а жесты повторяются поверх неё. Поэтому Escape её не
    /// стирает, а Undo отменяет отдельно. Без жеста это обычная команда.
    pub fn apply_beside_gesture(
        &mut self,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        self.apply_beside_gesture_by(&Signature::OWNER, place, command)
    }

    fn apply_beside_gesture_by(
        &mut self,
        signature: &Signature,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, CommandError> {
        let edited = self.prepare(place, &command)?;
        if self.gestures.contains_key(&signature.author) {
            self.typing.remove(&signature.author);
        }
        Ok(self.confirm(signature, place, edited, Entry::Own, None))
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
        if self.revision != since || self.gesture_active() {
            return self.apply(place, command);
        }
        let edited = self.prepare(place, &command)?;
        self.finish_typing();
        Ok(self.confirm(&Signature::OWNER, place, edited, Entry::Last, None))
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

    /// Делает подготовленную правку новой версией документа; `claims` — см. [`Self::issue`]. Пустая ни версии, ни записи
    /// истории не оставляет: иначе превью и история обманывались бы.
    fn confirm(
        &mut self,
        signature: &Signature,
        place: Place,
        edited: Edited,
        entry: Entry,
        claims: Option<Claims>,
    ) -> CommandOutcome {
        let Edited { document, change } = edited;
        let before = self.confirmed.clone();
        if !change.is_unchanged() {
            let before_revision = self.revision;
            self.issue(signature, document, claims);
            let published = Published {
                signature: signature.clone(),
                change: change.clone(),
                place,
                before: before.clone(),
                after: self.confirmed.clone(),
                before_revision,
                revision: self.revision,
            };
            self.remember(published, entry);
            self.forget_versions();
        }
        let after = self.confirmed.clone();
        let snapshots = Snapshots { before, after };
        CommandOutcome::new(self.revision, place, change, snapshots)
    }

    /// Выпускает следующую версию документа: других дорог у неё нет. `claims` — что она заняла, если это уже посчитали.
    ///
    /// Жесты пересчитываются поверх неё целиком, чья бы она ни была.
    fn issue(&mut self, signature: &Signature, document: Project, claims: Option<Claims>) {
        self.meet(signature.author);
        let before = std::mem::replace(&mut self.confirmed, document);
        // Ревизия растёт вперёд и при отмене: превью не должно принять старый расчёт за свежий.
        self.revision = self.revision.advanced();
        let snapshots = [before, self.confirmed.clone()];
        let version = Version::new(self.revision, signature.clone(), snapshots);
        let version = version.claiming(claims);
        // Признак несохранённого считается от содержимого: вернулись к сохранённому — документ снова чистый.
        self.savepoint.refresh(&self.confirmed);
        for (author, gesture) in &mut self.gestures {
            let hand = Hand {
                place: gesture.place(),
                knowledge: &self.knowledge,
            };
            if *author == signature.author {
                gesture.replay_on(&self.confirmed, hand);
            } else {
                gesture.replay_on_foreign(&self.confirmed, hand);
            }
        }
        self.versions.push(version, &mut self.memory);
    }

    /// К документу подключился ещё один клиент. С этой минуты помнят каждую версию: он вправе прислать правку от той, которую
    /// видел. Кто правит сам, о том узнают и без этого.
    pub fn share(&mut self) {
        self.versions.keep(&mut self.memory);
    }

    /// Снова правит одно окно: прежние версии спросить некому, и память они больше не держат.
    pub fn stop_sharing(&mut self) {
        while let Some(version) = self.versions.forget_oldest(&mut self.memory) {
            self.history.settle(&version);
        }
        self.versions.stop_keeping(&mut self.memory);
    }

    fn meet(&mut self, author: Author) {
        if author != Author::OWNER {
            self.share();
        }
    }

    /// Прошлое держится в общих пределах. Первыми уходят версии: без них клиент перечитает документ, а без шага человек
    /// останется без отмены.
    fn forget_versions(&mut self) {
        let limits = self.history.limits();
        while self.versions.count() >= limits.states.get()
            || (self.memory.bytes() > limits.bytes && self.versions.count() > 1)
        {
            let Some(version) = self.versions.forget_oldest(&mut self.memory) else {
                break;
            };
            self.history.settle(&version);
        }
        self.history.make_room(&mut self.memory);
    }

    fn remember(&mut self, published: Published, entry: Entry) {
        let is_typing = published.change.is_typing();
        let author = published.signature.author;
        match entry {
            Entry::Last => self.history.amend(published, &mut self.memory),
            Entry::Own if is_typing && self.typing.contains(&author) => {
                self.history.extend(published, &mut self.memory);
            }
            Entry::Own => self.history.record(published, &mut self.memory),
        }
        if is_typing && matches!(entry, Entry::Own) {
            self.typing.insert(author);
        } else {
            self.typing.remove(&author);
        }
    }

    /// Сколько состояний помнит история и сколько памяти держит всё прошлое: вместе с версиями для других клиентов.
    pub fn history_size(&self) -> HistorySize {
        HistorySize {
            states: self.history.states(),
            bytes: self.memory.bytes(),
        }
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
        // Жесты относились к прежнему проекту и не переносятся на новый.
        self.gestures.clear();
        self.typing.clear();
        // История нового проекта начинается с его собственного состояния.
        let limits = self.history.limits();
        self.memory = Memory::default();
        self.history = History::new(&document, limits, &mut self.memory);
        let known = match origin {
            DocumentOrigin::File { identity, .. } => identity,
            DocumentOrigin::New => None,
        };
        let identity = known.or_else(|| self.fresh_identity().map(ProjectIdentity::new));
        // Контрольная точка относится к новому документу: файл либо есть, либо его нет.
        let savepoint = match origin {
            // Новый проект ещё не записывали: файла нет.
            DocumentOrigin::New => SavePoint::new(&document),
            // Прочитанный файл: время его записи приходит от файла.
            DocumentOrigin::File { written_at, .. } => SavePoint::from_file(&document, written_at),
        };
        self.savepoint = savepoint.numbered_after(&self.savepoint);
        self.savepoint.set_identity(identity);
        // Номера материалов в другом проекте свои: прежние ответы к нему не относятся.
        self.knowledge = self.knowledge.for_another_project();
        // Ревизия растёт, а не начинается сначала: превью не примет снимок старого проекта за новый.
        self.revision = self.revision.advanced();
        let is_shared = self.versions.is_kept();
        self.versions = Versions::new(&document, self.revision);
        if is_shared {
            self.share();
        }
        // Новый документ становится живым.
        self.confirmed = document;
        // Возвращаем ревизию, на которой стоит открытый документ.
        self.revision
    }
}
