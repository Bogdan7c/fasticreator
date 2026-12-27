//! То, что лежит под замком: ядро клиентов, документ и связь между ними.
use super::{
    OWN_OPERATIONS,
    lock::{LockCost, Spent},
};
use crate::{
    clients::{Link, Standing},
    events::{Cause, News},
    hub::Hub,
    limits::SessionLimits,
    reasons,
    rights::Need,
    time::Now,
};
use document::{
    editor::{
        Author, DocumentRevision, EditorController, GestureDraft, GestureStamp, SaveState,
        SaveTicket, Standpoint,
    },
    model::project::Place,
};
use operations::Content;
use protocol::{
    ClientId, Decision, EventBody, FileState, GestureId, OperationId, ProjectId, Refusal,
    RefusalCode, ResourceId, Revision, Right, VariantId,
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
    /// Действия, которые сейчас выполняет программа.
    pub underway: BTreeSet<(ClientId, OperationId)>,
    pub awaited: Vec<Awaited>,
    /// Отданное в аренду. Ресурс живёт, пока жива аренда.
    pub lent: BTreeMap<ResourceId, Arc<dyn Any + Send + Sync>>,
    /// Какие версии сейчас пишут в файл и какая в нём лежит.
    pub writing: BTreeMap<SaveTicket, Revision>,
    pub in_file: Option<Revision>,
    /// Падение под замком: править больше нельзя.
    pub is_damaged: bool,
    /// Кто-то уже разбирает общие дела.
    pub is_tidying: bool,
    pub cost: LockCost,
    /// То, что под замком стало лишним.
    pub spent: Vec<Spent>,
    /// Что клиентам сказано о файле. `None` — ещё ничего.
    told_unsaved: Option<bool>,
    /// Срок, до которого сторож обещал спать.
    pub promised: Option<Duration>,
    names_given: u64,
}

/// Открытый проект. После смены это уже другой мир, даже если файл открыли тот же самый: номера объектов и версий прежнего к
/// нему не относятся.
#[derive(Clone, Debug)]
pub(super) struct World {
    pub project: ProjectId,
    /// Каким по счёту в этой сессии он открыт.
    pub number: u64,
    /// Его первая версия.
    pub first: Revision,
}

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
    pub fn by_author(&self) -> BTreeMap<Author, ClientId> {
        let people = self.authors.iter();
        people.map(|(client, author)| (*author, *client)).collect()
    }
}

/// Чей это жест и что его клиенту показали.
#[derive(Clone, Debug)]
pub(super) struct Hand {
    pub client: ClientId,
    pub gesture: GestureId,
    pub place: protocol::Place,
    /// Номер последней показанной пробы. Ноль — показывать ещё нечего.
    pub number: u64,
    /// Отпечаток её команд: по нему узнают повтор.
    pub shown: Option<crate::Fingerprint>,
    /// Какой кадр клиент видел.
    pub told: GestureStamp,
    /// Имена, которыми клиент назвал созданное в последней пробе.
    pub names: operations::Account,
}

/// Просьба, которой не хватило ответов служб.
#[derive(Clone, Debug)]
pub(super) struct Awaited {
    pub client: ClientId,
    pub operation: OperationId,
    pub wanted: Wanted,
    pub questions: Vec<document::model::knowledge::Question>,
}

#[derive(Clone, Debug)]
pub(super) enum Wanted {
    Edit {
        place: Place,
        commands: Vec<protocol::Command>,
    },
    /// Подтверждение своего жеста.
    Gesture(GestureId),
}

pub(super) const fn told(revision: DocumentRevision) -> Revision {
    Revision(revision.value())
}

pub(super) const fn named(revision: Revision) -> DocumentRevision {
    DocumentRevision::numbered(revision.0)
}

impl Inside {
    pub fn new(
        hub: Hub,
        editor: EditorController,
        limits: SessionLimits,
        project: ProjectId,
    ) -> Self {
        let first = told(editor.revision());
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
            underway: BTreeSet::new(),
            awaited: Vec::new(),
            lent: BTreeMap::new(),
            writing: BTreeMap::new(),
            in_file,
            is_damaged: false,
            is_tidying: false,
            cost: LockCost::default(),
            spent: Vec::new(),
            told_unsaved: None,
            promised: None,
            names_given: 0,
        }
    }

    pub fn revision(&self) -> Revision {
        told(self.editor.revision())
    }

    pub fn author_of(&mut self, link: Link) -> Result<Author, Refusal> {
        let standing = self.hub.standing(link)?;
        Ok(self.people.author_of(link.client(), standing))
    }

    pub fn is_owner(&self, link: Link) -> bool {
        matches!(self.hub.standing(link), Ok(Standing::Owner))
    }

    /// Имя операции, которую клиент не назвал: по нему её отменяют и находят в журнале. Повторов у таких нет.
    pub fn name_an_operation(&mut self) -> Result<OperationId, Refusal> {
        self.names_given += 1;
        let name = format!("{OWN_OPERATIONS}:{}", self.names_given);
        OperationId::new(name).map_err(|_| Refusal::new(RefusalCode::Failed))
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

    fn replaced(&self) -> Refusal {
        Refusal::new(RefusalCode::Conflict)
            .because(reasons::PROJECT_REPLACED)
            .with("project", self.world.project.as_str())
            .with("revision", self.revision().0)
    }

    /// Откуда правят. Версии, которую клиент назвал, может уже не быть: тогда ему пора перечитать документ.
    pub fn standpoint(
        &self,
        author: Author,
        expected: Option<Revision>,
    ) -> Result<Standpoint, Refusal> {
        let expected = expected.unwrap_or_else(|| self.revision());
        self.check_seen(expected)?;
        let stand = self.editor.standpoint(author, named(expected));
        stand.ok_or_else(|| self.forgotten("expected"))
    }

    /// Могла ли такая версия быть у этого проекта.
    pub fn check_seen(&self, expected: Revision) -> Result<(), Refusal> {
        let now = self.revision();
        let is_older = expected < self.world.first;
        if is_older && self.world.number > FIRST_WORLD {
            return Err(self.replaced().in_field("expected"));
        }
        if is_older || expected > now {
            return Err(Refusal::new(RefusalCode::Malformed)
                .because(reasons::REVISION_UNKNOWN)
                .in_field("expected")
                .with("revision", now.0));
        }
        Ok(())
    }

    pub fn forgotten(&self, field: &str) -> Refusal {
        Refusal::new(RefusalCode::Conflict)
            .because(reasons::REVISION_FORGOTTEN)
            .in_field(field)
            .with("revision", self.revision().0)
    }

    /// Видит ли клиент тексты, названия и пути.
    pub fn content_for(
        &mut self,
        link: Link,
        variant: VariantId,
        now: Now,
    ) -> Result<Content, Refusal> {
        let need = Need::new(Right::ReadContent).in_variant(variant);
        let verdict = self.hub.explain(link, &need, now)?;
        Ok(match verdict.decision {
            Decision::Allow => Content::Shown,
            Decision::Ask | Decision::Deny => Content::Hidden,
        })
    }

    pub fn hand_of(
        &mut self,
        link: Link,
        gesture: GestureId,
    ) -> Result<(Author, &mut Hand), Refusal> {
        let author = self.author_of(link)?;
        let hand = self.hands.get_mut(&author);
        let own = hand.filter(|hand| hand.gesture == gesture && hand.client == link.client());
        own.map(|hand| (author, hand)).ok_or_else(|| {
            Refusal::new(RefusalCode::NotFound)
                .because(reasons::GESTURE_OVER)
                .with("gesture", gesture.0)
        })
    }

    pub fn draft_of(&self, author: Author) -> Result<GestureDraft, Refusal> {
        let draft = self.editor.gesture_draft(author);
        draft.ok_or_else(|| Refusal::new(RefusalCode::NotFound).because(reasons::GESTURE_OVER))
    }

    /// Жест кончился: у документа, у ядра и у самой сессии.
    pub fn close_hand(&mut self, link: Link, author: Author) {
        if let Some(hand) = self.hands.remove(&author) {
            self.editor.cancel_gesture_by(author);
            // Отказ значит, что ядро его уже закрыло: отозвали право или оборвалась связь.
            let _ = self.hub.end_gesture(link, hand.gesture);
        }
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

    /// Доводит до конца всё, что следует из сделанного, и отдаёт то, что стало лишним. Зовётся последним при каждом входе.
    pub fn settle(&mut self, now: Now) -> Vec<Spent> {
        self.tell_about_the_file(now);
        let cleanup = self.hub.take_cleanup();
        for (client, gesture) in cleanup.gestures {
            let mut hands = self.hands.iter();
            let own = hands.find(|(_, hand)| hand.client == client && hand.gesture == gesture);
            if let Some(author) = own.map(|(author, _)| *author) {
                self.hands.remove(&author);
                self.editor.cancel_gesture_by(author);
            }
        }
        for resource in cleanup.resources {
            if let Some(resource) = self.lent.remove(&resource) {
                self.spent.push(Box::new(resource));
            }
        }
        let hub = &self.hub;
        self.people.authors.retain(|client, _| hub.knows(*client));
        let has_guests = self.hub.remembers_guests();
        if self.editor.is_shared() && !has_guests {
            self.editor.end_sharing();
        }
        self.wake_the_keeper();
        std::mem::take(&mut self.spent)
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
            self.tell_saved(self.revision(), now);
        }
    }

    /// Эта версия лежит в файле. Всё, что новее, ещё предстоит сверить.
    pub fn tell_saved(&mut self, revision: Revision, now: Now) {
        self.in_file = Some(revision);
        self.told_unsaved = Some(false);
        let body = EventBody::Saved {
            variant: super::MAIN,
            revision,
            project: self.world.project.clone(),
        };
        self.hub.publish(News::new(Cause::kernel(), body), now);
    }

    /// Открыт другой проект.
    pub fn enter_world(&mut self, project: ProjectId, now: Now) {
        let first = self.revision();
        self.world = World {
            project,
            number: self.world.number + 1,
            first,
        };
        self.in_file = self.editor.document_in_file().map(|_| first);
        self.hands.clear();
        self.awaited.clear();
        self.writing.clear();
        self.told_unsaved = None;
        self.is_damaged = false;
        self.hub.replace_project(&self.world.project, now);
    }
}
