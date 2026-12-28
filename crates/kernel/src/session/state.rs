//! То, что лежит под замком: ядро клиентов, документ и связь между ними.
use super::{
    disputes::Sight,
    hands::{Fallen, Hand},
    host::NoEdits,
    lock::LockCost,
    package::{Case, Halt, Since},
    waiting::Awaited,
};
use crate::{
    clients::{Link, Standing},
    detail::Detail,
    events::{Cause, News},
    hub::{Hub, Spent},
    limits::SessionLimits,
    operations::{BasedOn, Operation, Recall},
    reasons,
    rights::Need,
    time::Now,
};
use document::editor::{
    Author, DocumentRevision, EditorController, SaveState, SaveTicket, Standpoint,
};
use protocol::{
    ClientId, Decision, EventBody, EventNumber, FileState, OperationId, ProjectId, Refusal,
    RefusalCode, ResourceId, Revision, Right,
};
use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

pub(super) struct Inside {
    pub hub: Hub,
    pub editor: EditorController,
    pub limits: SessionLimits,
    pub world: World,
    pub people: People,
    /// Открытые жесты: у каждого автора один.
    pub hands: BTreeMap<Author, Hand>,
    /// Последний жест каждого клиента, снятый не им самим: на любую просьбу о нём отвечают причиной.
    pub fallen: BTreeMap<ClientId, Fallen>,
    /// Действия, которые сейчас выполняет программа.
    pub underway: BTreeSet<(ClientId, OperationId)>,
    pub awaited: Vec<Arc<Awaited>>,
    /// Отданное в аренду. Ресурс живёт, пока жива аренда.
    pub lent: BTreeMap<ResourceId, Arc<dyn Any + Send + Sync>>,
    /// Какие версии сейчас пишут в файл и какая в нём лежит.
    pub writing: BTreeMap<SaveTicket, Writing>,
    pub in_file: Option<Released>,
    /// Падение под замком: править больше нельзя.
    pub is_damaged: bool,
    /// Почему правок от чужих клиентов сейчас не берут. Пусто — берут.
    pub no_edits: BTreeSet<NoEdits>,
    /// Кто-то уже разбирает общие дела.
    pub is_tidying: bool,
    pub cost: LockCost,
    /// То, что под замком стало лишним.
    pub spent: Spent,
    /// После какого события появилась каждая из версий, которые ещё помнят.
    released: BTreeMap<Revision, EventNumber>,
    /// Что клиентам сказано о файле. `None` — ещё ничего.
    told_unsaved: Option<bool>,
    /// Почему в файл сейчас не записать. Знает об этом программа: диска ядро не касается.
    pub file_trouble: Option<&'static str>,
    /// Срок, до которого сторож обещал спать.
    pub promised: Option<Duration>,
}

/// Версия и событие, которым о ней рассказали: после него идёт всё, чего в этой версии ещё нет.
#[derive(Clone, Copy, Debug)]
pub(super) struct Released {
    pub revision: Revision,
    pub event: EventNumber,
}

/// Версия, которую пишут в файл, и из-за кого.
#[derive(Clone, Debug)]
pub(super) struct Writing {
    pub version: Released,
    pub cause: Cause,
}

/// Открытый проект. После смены это уже другой мир, даже если файл открыли тот же самый: номера объектов и версий прежнего к
/// нему не относятся.
#[derive(Clone, Debug)]
pub(super) struct World {
    pub project: ProjectId,
    /// Каким по счёту в этой сессии он открыт.
    pub number: u64,
    /// Его первая версия.
    pub first: Released,
}

/// Имя вместо проекта у дел самой программы: настройки не принадлежат ни одному.
const PROGRAM: &str = "program";

/// Проект, с которым сессия началась: версий раньше его первой не было ни у кого.
const FIRST_WORLD: u64 = 1;

impl World {
    /// Под этим именем ядро помнит ответы на операции. Сохранение под другим именем личность меняет, а мир — нет.
    pub fn key(&self) -> ProjectId {
        ProjectId::new(format!("world-{}", self.number)).unwrap_or_else(|_| self.project.clone())
    }
}

/// Кто под каким именем правит документ. Имя выдают один раз и другому уже не достаётся.
#[derive(Default)]
pub(super) struct People {
    authors: BTreeMap<ClientId, Author>,
    last: u64,
}

impl People {
    fn author_of(&mut self, client: ClientId, standing: &Standing) -> Author {
        *self.authors.entry(client).or_insert_with(|| {
            // Окна владельца делят одно имя: человек за ними один, и отмена у него общая.
            if *standing == Standing::Owner {
                return Author::OWNER;
            }
            self.last += 1;
            Author::new(self.last)
        })
    }

    /// Клиенты по их именам: для рассказа о том, чья работа мешает.
    fn by_author(&self) -> BTreeMap<Author, ClientId> {
        let people = self.authors.iter();
        people.map(|(client, author)| (*author, *client)).collect()
    }
}

pub(super) const fn told(revision: DocumentRevision) -> Revision {
    Revision(revision.value())
}

pub(super) const fn named(revision: Revision) -> DocumentRevision {
    DocumentRevision::numbered(revision.0)
}

pub(super) fn edit_right() -> Need {
    Need::new(Right::EditDirectly).in_variant(super::MAIN)
}

/// Права, с которыми документ видят целиком, вместе с текстами и путями.
pub(super) fn sight_rights() -> [Need; 2] {
    [Right::ReadProject, Right::ReadContent].map(|right| Need::new(right).in_variant(super::MAIN))
}

impl Inside {
    pub fn new(
        hub: Hub,
        editor: EditorController,
        limits: SessionLimits,
        project: ProjectId,
    ) -> Self {
        let first = Released {
            revision: told(editor.revision()),
            event: hub.last_event(),
        };
        let in_file = editor.document_in_file().map(|_| first);
        Self {
            hub,
            editor,
            limits,
            world: World {
                project,
                number: FIRST_WORLD,
                first,
            },
            people: People::default(),
            hands: BTreeMap::new(),
            fallen: BTreeMap::new(),
            underway: BTreeSet::new(),
            awaited: Vec::new(),
            lent: BTreeMap::new(),
            writing: BTreeMap::new(),
            in_file,
            is_damaged: false,
            no_edits: BTreeSet::new(),
            is_tidying: false,
            cost: LockCost::default(),
            spent: Spent::default(),
            released: BTreeMap::new(),
            told_unsaved: None,
            file_trouble: None,
            promised: None,
        }
    }

    pub fn revision(&self) -> Revision {
        told(self.editor.revision())
    }

    /// Живо ли ещё это подключение. Об отказе здесь не рассказывают и не помнят его: просьба дойдёт через следующее.
    pub fn check_here<F>(&self, link: Link) -> Result<(), Halt<F>> {
        self.hub.standing(link).map(drop).map_err(Halt::Told)
    }

    pub fn author_of(&mut self, link: Link) -> Result<Author, Refusal> {
        let standing = self.hub.standing(link)?;
        Ok(self.people.author_of(link.client(), standing))
    }

    pub fn is_owner(&self, link: Link) -> bool {
        matches!(self.hub.standing(link), Ok(Standing::Owner))
    }

    /// Не была ли эта операция уже выполнена. Об ответе «помню другую» или «не помню» рассказывают здесь же, а запоминать его
    /// нельзя: ключ уже занят.
    pub fn recall<F>(&mut self, case: &Case, now: Now) -> Result<(), Halt<F>> {
        let Some(memo) = self.memo_of(case) else {
            return Ok(());
        };
        match self.hub.recall(case.link, &memo, now) {
            Ok(Recall::New) => Ok(()),
            Ok(Recall::Repeated(reply)) => Err(Halt::Repeated(reply)),
            Err(refusal) => {
                // Об отказе в праве ядро рассказало само.
                if refusal.code != RefusalCode::Forbidden {
                    self.hub.publish_refusal(case.cause(), &refusal, now);
                }
                Err(Halt::Told(refusal))
            }
        }
    }

    /// Под чем ядро помнит ответ. `None` — повторять такую просьбу нечем.
    pub fn memo_of(&self, case: &Case) -> Option<Operation> {
        let kept = case.key.as_ref()?;
        let mut project = self.world.key();
        let based_on = match kept.based_on {
            Since::Seen(based_on) => based_on,
            Since::Gesture(gesture) => {
                if self.holds(case.link, gesture) {
                    BasedOn::StillOpen
                } else {
                    BasedOn::Nothing
                }
            }
            Since::Program => {
                project = ProjectId::new(PROGRAM).unwrap_or(project);
                BasedOn::StillOpen
            }
        };
        Some(Operation {
            project,
            id: case.operation.clone(),
            fingerprint: kept.fingerprint,
            based_on,
        })
    }

    /// Можно ли выпустить правку этого клиента. Смотрят под тем же замком, под которым она выйдет: после
    /// [`Host::refuse_edits`](super::Host::refuse_edits) чужих правок в документе уже не прибавится.
    pub fn check_taken(&self, link: Link) -> Result<(), Refusal> {
        self.check_sound()?;
        let why = self.no_edits.first().filter(|_| !self.is_owner(link));
        Err(match why {
            None => return Ok(()),
            Some(NoEdits::Ending) => {
                Refusal::new(RefusalCode::Unavailable).because(reasons::SESSION_CLOSING)
            }
            Some(NoEdits::Parting) => Refusal::new(RefusalCode::Busy).because(reasons::WINDOW_BUSY),
        })
    }

    /// Можно ли сейчас править.
    pub fn check_sound(&self) -> Result<(), Refusal> {
        if self.is_damaged {
            return Err(Refusal::new(RefusalCode::Failed).because(reasons::SESSION_DAMAGED));
        }
        Ok(())
    }

    /// Не открыли ли за время подготовки другой проект.
    pub fn check_world(&self, number: u64) -> Result<(), Refusal> {
        if self.world.number == number {
            return Ok(());
        }
        Err(self.replaced())
    }

    pub fn replaced(&self) -> Refusal {
        Refusal::new(RefusalCode::Conflict)
            .because(reasons::PROJECT_REPLACED)
            .with("project", self.world.project.as_str())
            .with("revision", self.revision().0)
            .with("event", self.hub.last_event().0)
    }

    /// Откуда правят. Версии, которую клиент назвал, может уже не быть: тогда ему пора перечитать документ.
    pub fn standpoint(
        &self,
        author: Author,
        expected: Option<Revision>,
    ) -> Result<Standpoint, Refusal> {
        let expected = expected.unwrap_or_else(|| self.revision());
        self.check_seen(expected)
            .map_err(|refusal| refusal.in_field("expected"))?;
        let stand = self.editor.standpoint(author, named(expected));
        stand.ok_or_else(|| self.forgotten("expected"))
    }

    /// Могла ли такая версия быть у этого проекта.
    pub fn check_seen(&self, seen: Revision) -> Result<(), Refusal> {
        let is_older = seen < self.world.first.revision;
        if is_older && self.world.number > FIRST_WORLD {
            return Err(self.replaced());
        }
        let now = self.revision();
        if is_older || seen > now {
            return Err(Refusal::new(RefusalCode::Malformed)
                .because(reasons::REVISION_UNKNOWN)
                .with("revision", now.0));
        }
        Ok(())
    }

    /// Мог ли клиент видеть такое событие, и не до смены ли проекта это было.
    pub fn check_event(&self, seen: EventNumber) -> Result<(), Refusal> {
        let last = self.hub.last_event();
        if seen > last {
            return Err(Refusal::new(RefusalCode::Malformed)
                .because(reasons::EVENT_UNKNOWN)
                .in_field("seen")
                .with("event", last.0));
        }
        if self.world.number > FIRST_WORLD && seen < self.world.first.event {
            return Err(self.replaced().in_field("seen"));
        }
        Ok(())
    }

    pub fn forgotten(&self, field: &str) -> Refusal {
        Refusal::new(RefusalCode::Conflict)
            .because(reasons::REVISION_FORGOTTEN)
            .in_field(field)
            .with("revision", self.revision().0)
    }

    /// Сколько документа клиенту видно.
    pub fn detail_for(&mut self, link: Link, now: Now) -> Result<Detail, Refusal> {
        let mut sees = |need: &Need| -> Result<bool, Refusal> {
            let verdict = self.hub.explain(link, need, now)?;
            Ok(verdict.decision == Decision::Allow)
        };
        let [project, content] = sight_rights();
        let [project, content] = [sees(&project)?, sees(&content)?];
        Ok(Detail::allowed(|right| match right {
            Right::ReadProject => project,
            _ => content,
        }))
    }

    /// Глазами кого рассказывать о споре.
    pub fn sight_of(&mut self, link: Link, now: Now) -> Result<Sight, Refusal> {
        Ok(Sight {
            detail: self.detail_for(link, now)?,
            people: self.people.by_author(),
            most: self.limits.conflicts_told,
        })
    }

    pub fn file_state(&self) -> FileState {
        match self.editor.save_state() {
            SaveState::NeverSaved => FileState::NeverSaved,
            SaveState::Dirty => FileState::Unsaved,
            SaveState::Saving => FileState::Saving,
            SaveState::Saved => FileState::Saved,
            SaveState::SaveFailed => FileState::Failed,
        }
    }

    /// Вышла версия `revision`: рассказывает о ней и запоминает, после какого события она появилась.
    pub fn tell_version(&mut self, case: &Case, revision: Revision, body: EventBody, now: Now) {
        let event = self.hub.publish(News::new(case.cause(), body), now);
        self.released.insert(revision, event);
        let oldest = told(self.editor.oldest_revision());
        while let Some(first) = self.released.first_entry()
            && *first.key() < oldest
        {
            first.remove();
        }
    }

    /// Нынешняя версия и событие, которым о ней рассказали.
    pub fn current(&self) -> Released {
        self.released_as(self.revision())
    }

    /// То же о прежней версии. У первой своего события нет: её принесла сама смена проекта.
    pub fn released_as(&self, revision: Revision) -> Released {
        let event = self.released.get(&revision).copied();
        Released {
            revision,
            event: event.unwrap_or(self.world.first.event),
        }
    }

    /// Отдаёт приготовленное дальше, если проверки прошли. Не прошли — откладывает: освобождать под замком документ или
    /// длинный отчёт нельзя.
    pub fn keep_if<T: Any + Send, E>(
        &mut self,
        checked: Result<(), E>,
        prepared: T,
    ) -> Result<T, E> {
        if let Err(refused) = checked {
            self.spent.leave(prepared);
            return Err(refused);
        }
        Ok(prepared)
    }

    /// Доводит до конца всё, что следует из сделанного, и отдаёт то, что стало лишним. Зовётся последним при каждом входе.
    pub fn settle(&mut self, now: Now) -> [Spent; 2] {
        self.tell_about_the_file(now);
        let cleanup = self.hub.take_cleanup();
        for (client, gesture) in cleanup.gestures {
            let mut hands = self.hands.iter();
            let own = hands.find(|(_, hand)| hand.client == client && hand.gesture == gesture);
            if let Some(author) = own.map(|(author, _)| *author) {
                self.drop_hand(author);
            }
        }
        for resource in cleanup.resources {
            if let Some(resource) = self.lent.remove(&resource) {
                self.spent.leave(resource);
            }
        }
        let hub = &self.hub;
        self.people.authors.retain(|client, _| hub.knows(*client));
        self.fallen.retain(|client, _| hub.knows(*client));
        self.forget_who_waits_no_more();
        let has_guests = self.hub.remembers_guests();
        if self.editor.is_shared() && !has_guests {
            self.editor.end_sharing();
        }
        self.wake_the_keeper();
        self.spent.leave(self.editor.take_leftovers());
        [std::mem::take(&mut self.spent), self.hub.take_spent()]
    }

    /// Сторож спит до обещанного ему срока. Появился более ранний — его будят.
    fn wake_the_keeper(&mut self) {
        let Some(next) = self.hub.next_deadline() else {
            return;
        };
        if self.promised.is_none_or(|promised| next < promised) {
            self.promised = Some(next);
            self.hub.ring_for_tick();
        }
    }

    /// Рассказывает, что документ разошёлся с файлом или снова с ним совпал.
    fn tell_about_the_file(&mut self, now: Now) {
        let Some(is_unsaved) = self.editor.has_unsaved() else {
            return;
        };
        if self.told_unsaved.unwrap_or_default() == is_unsaved {
            return;
        }
        self.told_unsaved = Some(is_unsaved);
        if is_unsaved {
            let body = EventBody::Unsaved {
                variant: super::MAIN,
                revision: self.revision(),
            };
            self.hub.publish(News::new(Cause::kernel(), body), now);
        } else if self.editor.document_in_file().is_some() {
            self.tell_saved(self.current(), Cause::kernel(), now);
        }
    }

    /// В файл не записать, или снова можно. О той же беде второй раз не говорят.
    pub fn tell_file_trouble(&mut self, reason: Option<&'static str>, now: Now) {
        if self.file_trouble == reason {
            return;
        }
        self.file_trouble = reason;
        crate::record::file_trouble(reason);
        let body = EventBody::FileTrouble {
            variant: super::MAIN,
            reason: reason.map(str::to_owned),
        };
        self.hub.publish(News::new(Cause::kernel(), body), now);
    }

    /// Эта версия лежит в файле. Всё, что новее, ещё предстоит сверить.
    pub fn tell_saved(&mut self, version: Released, cause: Cause, now: Now) {
        self.in_file = Some(version);
        self.told_unsaved = Some(false);
        let body = EventBody::Saved {
            variant: super::MAIN,
            revision: version.revision,
            project: self.world.project.clone(),
        };
        self.hub.publish(News::new(cause, body), now);
    }

    /// Открыт другой проект.
    pub fn enter_world(&mut self, project: ProjectId, now: Now) {
        let event = self.hub.replace_project(&project, now);
        let first = Released {
            revision: self.revision(),
            event,
        };
        self.world = World {
            project,
            number: self.world.number + 1,
            first,
        };
        self.in_file = self.editor.document_in_file().map(|_| first);
        self.released.clear();
        self.spent.leave(std::mem::take(&mut self.awaited));
        self.writing.clear();
        self.fallen.clear();
        self.told_unsaved = None;
        // О файле прежнего проекта: клиенты начинают со снимка, и события о конце беды не нужно.
        self.file_trouble = None;
        self.is_damaged = false;
        // Упавший посреди общих дел отметку за собой не снял. Живой её снимет сам, а двоим там не тесно.
        self.is_tidying = false;
    }
}
