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
//! | [`branching`] | Ветка: ещё один владелец документа, выросшего из этого |
//! | [`gestures`] | Жесты, по одному на автора |
//! | [`opening`] | Другой проект вместо текущего |
//! | [`saving`] | Запись в файл |
//! | [`steps`] | Отмена и повтор |
//!
//! Методы `release*` выпускают версию и сразу возвращаются: чужие жесты и лишнее прошлое остаются делами
//! ([`EditorController::next_chore`]). Так документ правят под замком. Остальные доделывают всё сами.
mod aside;
mod branching;
mod gestures;
mod opening;
mod saving;
mod steps;

pub use branching::Sprout;
pub use opening::{Former, Opening};

use super::{
    Basis, CommandOutcome, DocumentRevision,
    author::{Author, Signature},
    chores::{Leftovers, Turn},
    command::EditorCommand,
    error::CommandError,
    foreseen::Foreseen,
    gesture::OpenGesture,
    history::{Edit, History, HistoryLimits, HistorySize},
    outcome::{Revisions, Snapshots},
    publish::{Edited, Prepared},
    rebase::Hand,
    savepoint::SavePoint,
    versions::{Version, Versions},
    weights::{Measured, Memory},
};
use crate::model::{
    identity::{IdentitySource, ProjectIdentity},
    knowledge::Knowledge,
    project::{Place, Project},
};
use std::collections::{BTreeMap, BTreeSet};

// Владелец документа проекта: хранит его, применяет команды и ведёт историю правок.
#[derive(Debug)]
pub struct EditorController {
    /// Подтверждённый документ: он же стоит под курсором истории. Незаконченный жест в него не входит.
    pub(super) confirmed: Project,
    // Ревизия документа: растёт только на настоящем изменении и никогда не откатывается назад.
    pub(super) revision: DocumentRevision,
    /// Откуда берут номер следующей. У веток одного проекта счёт общий.
    pub(super) revisions: Revisions,
    // История правок: состояния документа для Undo и Redo.
    pub(super) history: History,
    /// Последние версии документа и что каждая записала.
    pub(super) versions: Versions,
    /// Сколько памяти держат история и версии вместе.
    pub(super) memory: Memory,
    /// Открытые жесты со своими снимками, по одному на автора. Друг друга они не видят.
    pub(super) gestures: BTreeMap<Author, OpenGesture>,
    /// Сколько жестов уже открывали: по этому числу жест узнают.
    gestures_begun: u64,
    /// Кто сейчас набирает текст: следующая его буква продолжает последнюю запись истории.
    typing: BTreeSet<Author>,
    // Контрольная точка сохранения: с ней сравнивается документ для признака dirty.
    pub(super) savepoint: SavePoint,
    /// Посчитанное о документе. Лежит рядом с ним, а не внутри: ни правкой, ни поводом сохраниться не становится.
    ///
    /// Контроллер правит то, что видит человек, поэтому берёт ответы как [`Basis::AsShown`](super::Basis::AsShown):
    /// пока расчёт не дошёл до этого кадра, годится прошлый ответ. Остальным клиентам прошлый не годится.
    pub(super) knowledge: Knowledge,
    /// Откуда берутся личности проектов. `None` — называть их некому: так у сценария и у проверок.
    identities: Option<Box<dyn IdentitySource>>,
    /// Прежнее, которое осталось освободить.
    pub(super) leftovers: Leftovers,
    /// Каким по счёту открыт этот документ.
    pub(super) opened: Turn,
}

/// Куда в истории ложится подтверждённая правка.
#[derive(Clone, Copy)]
pub(super) enum Entry {
    /// Своя запись. Буквы одного набора складываются в одну.
    Own,
    /// Дописывает последнюю: отменяются они вместе.
    Last,
    /// Записи нет: это не решение человека, а перемена в мире, и отменять её нечем. Чужие и свои отмены обходят её слиянием, как чужую правку.
    Nowhere,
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
            revisions: Revisions::default(),
            gestures: BTreeMap::new(),
            gestures_begun: 0,
            typing: BTreeSet::new(),
            knowledge: Knowledge::default(),
            identities: None,
            leftovers: Leftovers::default(),
            opened: Turn::default(),
        }
    }

    /// То же, но версии считают с `first`. Номер живёт только в запуске программы и в файл не пишется: со случайным началом
    /// версия, запомненная при прошлом запуске, не совпадёт с нынешней. Зовут до первой правки и до веток.
    #[must_use]
    pub fn counting_revisions_from(mut self, first: DocumentRevision) -> Self {
        self.revision = first;
        self.revisions = Revisions::after(first);
        self.versions = Versions::new(&self.confirmed, first);
        self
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
        Ok(self.confirm(signature, place, edited, Entry::Own))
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
        Ok(self.confirm(&Signature::OWNER, place, edited, Entry::Last))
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

    /// Делает подготовленную правку новой версией документа и сразу доделывает всё, что из этого следует.
    fn confirm(
        &mut self,
        signature: &Signature,
        place: Place,
        edited: Edited,
        entry: Entry,
    ) -> CommandOutcome {
        let outcome = self.release_edited(signature, place, edited, entry, Foreseen::default());
        self.finish_chores();
        outcome
    }

    /// Делает подготовленную правку новой версией документа. Пустая ни версии, ни записи истории не оставляет: иначе
    /// превью и история обманывались бы.
    pub(super) fn release_edited(
        &mut self,
        signature: &Signature,
        place: Place,
        edited: Edited,
        entry: Entry,
        foreseen: Foreseen,
    ) -> CommandOutcome {
        let Edited { document, change } = edited;
        let before = self.confirmed.clone();
        let is_new = !change.is_unchanged();
        if is_new {
            let before_revision = self.revision;
            let foreseen = self.expect(foreseen);
            self.issue(signature, document, foreseen);
            let edit = Edit {
                signature: signature.clone(),
                change: change.clone(),
                place,
                before: before.clone(),
                after: self.confirmed.clone(),
                before_revision,
                revision: self.revision,
            };
            self.remember(edit, entry);
            self.memory.expect(Measured::default());
        }
        let after = self.confirmed.clone();
        let snapshots = Snapshots { before, after };
        let outcome = CommandOutcome::new(self.revision, place, change, snapshots);
        if is_new { outcome.recorded() } else { outcome }
    }

    /// Взвешенное заранее отдаёт памяти: им воспользуются и версии, и история.
    fn expect(&mut self, mut foreseen: Foreseen) -> Foreseen {
        self.memory.expect(std::mem::take(&mut foreseen.measured));
        foreseen
    }

    /// Выпускает следующую версию документа: других дорог у неё нет. Жесты, чьи бы они ни были, после этого лежат на
    /// прежней: догнать новую — отдельное дело.
    fn issue(&mut self, signature: &Signature, document: Project, foreseen: Foreseen) {
        self.meet(signature.author);
        let before = std::mem::replace(&mut self.confirmed, document);
        // Ревизия растёт вперёд и при отмене: превью не должно принять старый расчёт за свежий.
        self.revision = self.revisions.next();
        let snapshots = [before, self.confirmed.clone()];
        let version = Version::new(self.revision, signature.clone(), snapshots);
        let version = version.claiming(foreseen.claims);
        // Признак несохранённого считается от содержимого: вернулись к сохранённому — документ снова чистый.
        let is_saved = foreseen.is_saved.as_ref();
        self.savepoint.refresh_knowing(&self.confirmed, is_saved);
        self.versions.push(version, &mut self.memory);
    }

    /// К документу подключился ещё один клиент. С этой минуты помнят каждую версию: он вправе прислать правку от той, которую
    /// видел. Кто правит сам, о том узнают и без этого.
    pub fn share(&mut self) {
        self.begin_sharing();
        self.finish_chores();
    }

    /// То же, но память посчитают потом: [`Self::next_chore`].
    pub fn begin_sharing(&mut self) {
        self.versions.keep();
    }

    /// Снова правит одно окно: прежние версии спросить некому, и память они больше не держат.
    pub fn stop_sharing(&mut self) {
        self.end_sharing();
        self.finish_chores();
    }

    /// То же, но забывают их потом, по одной: [`Self::next_chore`].
    pub const fn end_sharing(&mut self) {
        self.versions.close();
    }

    /// Помнят ли прежние версии для кого-то, кроме окна.
    pub fn is_shared(&self) -> bool {
        self.versions.is_kept()
    }

    fn meet(&mut self, author: Author) {
        if author != Author::OWNER {
            self.begin_sharing();
        }
    }

    fn remember(&mut self, edit: Edit, entry: Entry) {
        let is_typing = edit.change.is_typing();
        let author = edit.signature.author;
        match entry {
            Entry::Nowhere => return,
            Entry::Last => self.history.amend(edit, &mut self.memory),
            Entry::Own if is_typing && self.typing.contains(&author) => {
                self.history.extend(edit, &mut self.memory);
            }
            Entry::Own => self.history.record(edit, &mut self.memory),
        }
        if is_typing && matches!(entry, Entry::Own) {
            self.typing.insert(author);
        } else {
            self.typing.remove(&author);
        }
    }

    /// Та же память, посчитанная заново по снимкам.
    #[cfg(test)]
    pub(super) fn recounted_bytes(&self) -> usize {
        use super::history::recount::{recounted, remembered};
        let versions = self.versions.weights().map(|_| self.versions.remembered());
        let chains: Vec<_> = [remembered(&self.history)]
            .into_iter()
            .chain(versions)
            .collect();
        recounted(&chains)
    }

    /// Сколько состояний помнит история и сколько памяти держит всё прошлое: вместе с версиями для других клиентов.
    pub fn history_size(&self) -> HistorySize {
        HistorySize {
            states: self.history.states(),
            bytes: self.memory.bytes(),
        }
    }
}
