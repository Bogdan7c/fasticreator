//! То, что лежит под замком: ядро клиентов, документ и связь между ними.
use super::{
    branches::{Branch, Branches, no_such},
    disputes::Sight,
    hands::{Fallen, Hand},
    host::NoEdits,
    lock::LockCost,
    package::{Case, Halt, Since},
    waiting::Awaited,
};
use crate::{
    clients::{Link, Standing},
    detail::{Detail, Shown},
    events::{Cause, News},
    hub::{Hub, Spent},
    limits::SessionLimits,
    operations::{BasedOn, Operation, Recall},
    reasons,
    rights::Need,
    time::Now,
};
use document::{
    editor::{
        Author, DocumentOrigin, DocumentRevision, EditorController, HistoryLimits, SaveState,
        SaveTicket, Standpoint,
    },
    model::{ids::ClipId, project::Project},
    project_file::Variants,
};
use operations::wire::ids::Numbered as _;
use protocol::{
    ClientId, Decision, EventBody, EventNumber, FileState, OperationId, ProjectId, ProjectOpened,
    Refusal, RefusalCode, ResourceId, Revision, Right, VariantId,
};
use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

pub(super) struct Inside {
    pub hub: Hub,
    pub branches: Branches,
    /// Какую ветку показывает каждый клиент. Ещё не смотрел — главную, а окно владельца — ту, что показывали последней.
    pub chosen: BTreeMap<ClientId, Chosen>,
    pub limits: SessionLimits,
    pub world: World,
    /// Чем сменяли проект, по порядку: первым — тот, с которым сессия началась. По записи на открытие, поэтому счёт мал.
    pub successors: Vec<ProjectOpened>,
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
    /// Что сейчас пишут в файл.
    pub writing: BTreeMap<SaveTicket, Writing>,
    /// Падение под замком: править больше нельзя.
    pub is_damaged: bool,
    /// Почему правок от чужих клиентов сейчас не берут. Пусто — берут.
    pub no_edits: BTreeSet<NoEdits>,
    /// Кто-то уже разбирает общие дела.
    pub is_tidying: bool,
    pub cost: LockCost,
    /// То, что под замком стало лишним.
    pub spent: Spent,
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

/// Проект, который пишут в файл: все ветки одним снимком.
#[derive(Clone, Debug)]
pub(super) struct Writing {
    pub cause: Cause,
    /// Ветки, их метки записи и версии. Главной здесь нет: по её метке запись и находят.
    pub grown: Vec<(VariantId, SaveTicket, Released)>,
    pub main: Released,
    /// При каком счёте перемен записан список веток.
    pub changes: u64,
}

/// Ветки, которые открывают вместе с проектом, и откуда он взялся.
#[derive(Clone, Debug)]
pub(super) struct Planted {
    pub variants: Variants,
    pub origin: DocumentOrigin,
    /// Клипы, которых пришлось отпустить: в файле они держались друг за друга по кругу.
    pub untied: Arc<[ClipId]>,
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
    /// Когда его открыли, по ровному счёту ядра.
    pub opened_at: Duration,
    /// Чьи связи сняли, открывая: в файле они шли по кругу.
    pub untied: Arc<[ClipId]>,
}

/// Имя вместо проекта у дел самой программы: настройки не принадлежат ни одному.
const PROGRAM: &str = "program";

/// Проект, с которым сессия началась: версий раньше его первой не было ни у кого.
pub(super) const FIRST_WORLD: u64 = 1;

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
    pub fn author_of(&mut self, client: ClientId, standing: &Standing) -> Author {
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

/// Ветка, которую показывает клиент.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Chosen {
    Here(VariantId),
    /// Ту, что он видел, убрали. Пока он не взглянул снова, правки его не принимают: сделаны они были не для той, где он
    /// теперь оказался.
    Moved {
        gone: VariantId,
        to: VariantId,
    },
}

impl Chosen {
    const fn variant(self) -> VariantId {
        match self {
            Self::Here(variant) | Self::Moved { to: variant, .. } => variant,
        }
    }
}

/// Какую ветку имеют в виду.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Where {
    Named(VariantId),
    /// Ту, которую клиент показывает. Которая она, узнают под тем же замком, что и права.
    Chosen,
}

/// Ветка, с которой работают, и право, которого требует её правка: у ветки, которую клиент завёл сам, оно своё.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Site {
    pub variant: VariantId,
    edit: Right,
}

impl Site {
    /// Место, где клиент уже получил право `edit` править.
    pub const fn held(variant: VariantId, edit: Right) -> Self {
        Self { variant, edit }
    }

    /// Право править здесь.
    pub fn editing(self) -> Need {
        Need::new(self.edit).in_variant(self.variant)
    }

    /// Права, с которыми документ видят целиком, вместе с текстами и путями.
    pub fn seeing(self) -> [Need; 2] {
        [Right::ReadProject, Right::ReadContent]
            .map(|right| Need::new(right).in_variant(self.variant))
    }

    /// Права кода внутри программы, который здесь правит: он видит документ целиком.
    pub fn own_code(self) -> Vec<Need> {
        let mut needs = vec![self.editing()];
        needs.extend(self.seeing());
        needs
    }

    /// Право, которого просьба требует здесь. Которым из прав на правку обходятся, решает место, а не команда.
    pub fn need(self, right: Right) -> Need {
        match right {
            Right::EditOwnVariant | Right::EditDirectly => self.editing(),
            own => Need::new(own).in_variant(self.variant),
        }
    }
}

/// На что действует просьба.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ground {
    One(Site),
    /// На весь проект или на саму программу.
    Whole,
}

impl From<Site> for Ground {
    fn from(site: Site) -> Self {
        Self::One(site)
    }
}

impl Ground {
    /// Право, которого просьба требует здесь.
    ///
    /// Весь проект — не ветка: его не смягчить до своей, и право спрашивают без названной ветки. Выданного на одну из них
    /// такому мало, а запрет в любой из них — запрет.
    pub fn need(self, right: Right) -> Need {
        match (self, right) {
            (Self::One(site), _) => site.need(right),
            (Self::Whole, Right::EditOwnVariant) => Need::new(Right::EditDirectly),
            (Self::Whole, _) => Need::new(right),
        }
    }

    /// Ветка, о которой просили. У того, что касается всего проекта, это главная: она есть всегда.
    pub const fn variant(self) -> VariantId {
        match self {
            Self::One(site) => site.variant,
            Self::Whole => VariantId::MAIN,
        }
    }
}

impl Inside {
    pub fn new(
        hub: Hub,
        (editor, past): (EditorController, HistoryLimits),
        limits: SessionLimits,
        project: ProjectId,
    ) -> Self {
        let main = Branch::new(editor, hub.last_event());
        let first = main.first;
        Self {
            hub,
            branches: Branches::new(main, past),
            chosen: BTreeMap::new(),
            limits,
            world: World {
                project,
                number: FIRST_WORLD,
                first,
                opened_at: Duration::ZERO,
                untied: Arc::default(),
            },
            successors: Vec::new(),
            people: People::default(),
            hands: BTreeMap::new(),
            fallen: BTreeMap::new(),
            underway: BTreeSet::new(),
            awaited: Vec::new(),
            lent: BTreeMap::new(),
            writing: BTreeMap::new(),
            is_damaged: false,
            no_edits: BTreeSet::new(),
            is_tidying: false,
            cost: LockCost::default(),
            spent: Spent::default(),
            file_trouble: None,
            promised: None,
        }
    }

    pub fn branch(&self, variant: VariantId) -> Result<&Branch, Refusal> {
        self.branches.get(variant).ok_or_else(|| no_such(variant))
    }

    pub fn branch_mut(&mut self, variant: VariantId) -> Result<&mut Branch, Refusal> {
        self.branches
            .get_mut(variant)
            .ok_or_else(|| no_such(variant))
    }

    /// Документ этой ветки.
    pub fn editor(&mut self, variant: VariantId) -> Result<&mut EditorController, Refusal> {
        Ok(&mut self.branch_mut(variant)?.editor)
    }

    pub fn revision(&self, variant: VariantId) -> Result<Revision, Refusal> {
        Ok(self.branch(variant)?.revision())
    }

    /// Какую ветку клиент показывает.
    pub fn chosen_by(&self, link: Link) -> VariantId {
        let chosen = self.chosen.get(&link.client());
        let usual = if self.is_owner(link) {
            self.branches.shown()
        } else {
            VariantId::MAIN
        };
        chosen.map_or(usual, |chosen| chosen.variant())
    }

    /// Какую ветку клиент правит. Отказ — ту, что он видел, уже убрали: молча лечь в другую его правка не должна.
    pub fn variant_at(&self, link: Link, place: Where) -> Result<VariantId, Refusal> {
        match (place, self.chosen.get(&link.client())) {
            (Where::Named(variant), _) => Ok(variant),
            (Where::Chosen, Some(Chosen::Moved { gone, .. })) => Err(no_such(*gone)),
            (Where::Chosen, _) => Ok(self.chosen_by(link)),
        }
    }

    /// Клиент взглянул на эту ветку: с неё он дальше и правит, какую бы ни показали в соседнем окне.
    pub fn stand_in(&mut self, link: Link, variant: VariantId) {
        self.chosen.insert(link.client(), Chosen::Here(variant));
    }

    /// Ветку убрали: кто её показывал, видит теперь ту, откуда она выросла.
    pub fn move_out_of(&mut self, gone: VariantId, to: VariantId) {
        for chosen in self.chosen.values_mut() {
            *chosen = match *chosen {
                Chosen::Here(variant) if variant == gone => Chosen::Moved { gone, to },
                Chosen::Moved {
                    gone: first,
                    to: next,
                } if next == gone => Chosen::Moved { gone: first, to },
                other => other,
            };
        }
    }

    /// Завёл ли эту ветку тот же, кто просит. У коннектора своя ветка остаётся своей и после обрыва.
    pub fn is_own(&self, link: Link, variant: VariantId) -> bool {
        let made_by = self.branches.grown(variant).map(|grown| &grown.made_by);
        match (self.hub.standing(link), made_by) {
            (Ok(Standing::Owner), Some(None)) => true,
            (Ok(Standing::Guest(own)), Some(Some(maker))) => own == maker,
            _ => false,
        }
    }

    /// Где клиент работает и какого права это требует. Есть ли такая ветка, здесь не говорят: об этом узнаёт только тот, у
    /// кого право уже есть.
    pub fn site(&mut self, link: Link, variant: VariantId, now: Now) -> Result<Site, Refusal> {
        let direct = Site {
            variant,
            edit: Right::EditDirectly,
        };
        if self.is_owner(link) || !self.is_own(link, variant) {
            return Ok(direct);
        }
        let own = Site {
            variant,
            edit: Right::EditOwnVariant,
        };
        let mut is_denied = |need: &Need| -> Result<bool, Refusal> {
            Ok(self.hub.explain(link, need, now)?.decision == Decision::Deny)
        };
        // Кому доверили править и чужое, тот правит и своё. Нет ни того, ни другого — в отказе названо меньшее из двух.
        let is_only_direct = is_denied(&own.editing())? && !is_denied(&direct.editing())?;
        Ok(if is_only_direct { direct } else { own })
    }

    /// Живо ли ещё это подключение. Об отказе здесь не рассказывают и не помнят его: просьба дойдёт через следующее.
    pub fn check_here<F>(&self, link: Link) -> Result<(), Halt<F>> {
        self.hub.standing(link).map(drop).map_err(Halt::Told)
    }

    pub fn author_of(&mut self, link: Link) -> Result<Author, Refusal> {
        let standing = self.hub.standing(link)?;
        Ok(self.people.author_of(link.client(), standing))
    }

    /// Клиенты по именам, под которыми они правят. Окна владельца делят одно имя, и названо одно из них.
    pub fn people_by_author(&self) -> BTreeMap<Author, ClientId> {
        self.people.by_author()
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
            .with("revision", self.branches.main().revision().0)
            .with("event", self.hub.last_event().0)
    }

    /// Откуда правят. Версии, которую клиент назвал, может уже не быть: тогда ему пора перечитать документ.
    pub fn standpoint(
        &self,
        author: Author,
        variant: VariantId,
        expected: Option<Revision>,
    ) -> Result<Standpoint, Refusal> {
        let branch = self.branch(variant)?;
        let expected = expected.unwrap_or_else(|| branch.revision());
        self.check_seen(variant, expected)
            .map_err(|refusal| refusal.in_field("expected"))?;
        let stand = branch.editor.standpoint(author, named(expected));
        stand.ok_or_else(|| forgotten("expected", branch.revision()))
    }

    /// Документ этой ветки, каким он был с версией `at`.
    pub fn document_at(&self, variant: VariantId, at: Revision) -> Result<Project, Refusal> {
        let branch = self.branch(variant)?;
        self.check_seen(variant, at)
            .map_err(|refusal| refusal.in_field("at"))?;
        let document = branch.editor.document_at(named(at));
        document.ok_or_else(|| forgotten("at", branch.revision()))
    }

    /// Могла ли такая версия быть у этой ветки этого проекта.
    pub fn check_seen(&self, variant: VariantId, seen: Revision) -> Result<(), Refusal> {
        if seen < self.world.first.revision && self.world.number > FIRST_WORLD {
            return Err(self.replaced());
        }
        let branch = self.branch(variant)?;
        let now = branch.revision();
        if seen < branch.first.revision || seen > now {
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
        // Номер другого запуска ничего не говорит о том, что открыто сейчас: в этом запуске клиент ещё ничего не видел.
        let is_from_another_run = self.hub.is_before_counting(seen);
        let is_before_the_switch = self.world.number > FIRST_WORLD && seen < self.world.first.event;
        if is_from_another_run || is_before_the_switch {
            return Err(self.replaced().in_field("seen"));
        }
        Ok(())
    }

    /// Сколько документа этой ветки клиенту видно без особого согласия.
    pub fn detail_for(
        &mut self,
        link: Link,
        variant: VariantId,
        now: Now,
    ) -> Result<Detail, Refusal> {
        let site = Site {
            variant,
            edit: Right::EditDirectly,
        };
        let [project, content] = site.seeing();
        let project = self.hub.is_open(link, &project, now)?;
        let content = self.hub.is_open(link, &content, now)?;
        Ok(Detail::allowed(|right| match right {
            Right::ReadProject => project,
            _ => content,
        }))
    }

    /// Права, без которых содержимое ветки `from` не перенести в `into`: иначе тексты, кадры и звук, закрытые от клиента в
    /// одной, он увидел бы в другой. `into` может ещё и не быть: спрашивают о номере, который она получит.
    ///
    /// Нужны они и тогда, когда право уже есть: согласие «один раз» тратится, только если его спрашивают вместе с остальными,
    /// а отобранное тем временем остановит и готовое.
    pub fn reading_to_carry(
        &mut self,
        link: Link,
        (from, into): (VariantId, VariantId),
        now: Now,
    ) -> Result<Vec<Need>, Refusal> {
        let mut needs = Vec::new();
        for right in [Right::ReadContent, Right::ReadFrames, Right::ReadSound] {
            let [there, here] = [from, into].map(|variant| Need::new(right).in_variant(variant));
            if self.hub.explain(link, &here, now)?.decision != Decision::Deny {
                needs.push(there);
            }
        }
        Ok(needs)
    }

    /// Глазами кого рассказывать о споре.
    pub fn sight_of(&mut self, link: Link, variant: VariantId, now: Now) -> Result<Sight, Refusal> {
        Ok(Sight {
            variant,
            shown: Shown::of(self.detail_for(link, variant, now)?, [variant]),
            people: self.people_by_author(),
            most: self.limits.conflicts_told,
        })
    }

    pub fn file_state(&self) -> FileState {
        match self.save_state() {
            SaveState::NeverSaved => FileState::NeverSaved,
            SaveState::Dirty => FileState::Unsaved,
            SaveState::Saving => FileState::Saving,
            SaveState::Saved => FileState::Saved,
            SaveState::SaveFailed => FileState::Failed,
        }
    }

    /// Вышла версия `revision` этой ветки: рассказывает о ней и запоминает, после какого события она появилась.
    pub fn tell_version(
        &mut self,
        cause: Cause,
        (variant, revision): (VariantId, Revision),
        body: EventBody,
        now: Now,
    ) {
        let event = self.hub.publish(News::new(cause, body), now);
        if let Some(branch) = self.branches.get_mut(variant) {
            branch.note(revision, event);
            let document = branch.editor.confirmed_document();
            let former = branch.recent.note(revision, document, now.running);
            self.spent.leave_all(former);
        }
        let former = self.branches.forget_gone(now.running);
        self.spent.leave_all(former);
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
        self.chosen.retain(|client, _| hub.knows(*client));
        self.forget_who_waits_no_more();
        let has_guests = self.hub.remembers_guests();
        for (_, branch) in self.branches.each_mut() {
            if branch.editor.is_shared() && !has_guests {
                branch.editor.end_sharing();
            }
            let leftovers = branch.editor.take_leftovers();
            if !leftovers.is_empty() {
                self.spent.leave(leftovers);
            }
        }
        self.wake_the_keeper();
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

    /// В файл не записать, или снова можно. О той же беде второй раз не говорят. Файл у веток один, и пишет его главная.
    pub fn tell_file_trouble(&mut self, reason: Option<&'static str>, now: Now) {
        if self.file_trouble == reason {
            return;
        }
        self.file_trouble = reason;
        crate::record::file_trouble(reason);
        let body = EventBody::FileTrouble {
            variant: VariantId::MAIN,
            reason: reason.map(str::to_owned),
        };
        self.hub.publish(News::new(Cause::kernel(), body), now);
    }

    /// Открыт другой проект.
    pub fn enter_world(&mut self, project: ProjectId, planted: Planted, now: Now) {
        let event = self.hub.replace_project(&project, now);
        let former = self.branches.main_mut().starts_again(event);
        self.spent.leave(former);
        let Planted {
            variants,
            origin,
            untied,
        } = planted;
        let (former, recent) = self.branches.plant(variants, origin, event);
        self.spent.leave_all(former);
        self.spent.leave(recent);
        self.world = World {
            project,
            number: self.world.number + 1,
            first: self.branches.main().first,
            opened_at: now.running,
            untied,
        };
        self.successors.push(ProjectOpened {
            event,
            project: self.world.project.clone(),
            kept_copy: None,
            silent_places: None,
            untied: self.world.untied.iter().map(|clip| clip.name()).collect(),
        });
        self.chosen.clear();
        self.spent.leave(std::mem::take(&mut self.awaited));
        self.writing.clear();
        self.fallen.clear();
        // О файле прежнего проекта: клиенты начинают со снимка, и события о конце беды не нужно.
        self.file_trouble = None;
        self.is_damaged = false;
        // Упавший посреди общих дел отметку за собой не снял. Живой её снимет сам, а двоим там не тесно.
        self.is_tidying = false;
    }
}

pub(super) fn forgotten(field: &str, now: Revision) -> Refusal {
    Refusal::new(RefusalCode::Conflict)
        .because(reasons::REVISION_FORGOTTEN)
        .in_field(field)
        .with("revision", now.0)
}
