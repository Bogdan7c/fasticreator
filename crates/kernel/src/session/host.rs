//! Рукоятка программы, внутри которой живёт сессия: проект, файлы, ответы служб, исполнители и сторож.
//!
//! У адаптеров её нет: чужой клиент просит о том же через [`Actions`](super::Actions), и решает за него программа.
use super::{
    Session, Shared,
    lock::{Lock, LockCost},
    ports::Ports,
    reads::Frozen,
    state::{Inside, Writing, told},
};
use crate::{
    bell::Ear,
    events::{Cause, News},
    hub::Hub,
    jobs::{JobOrder, JobRun, Outcome, Report, ResultIs, Settled},
    limits::{HubLimits, SessionLimits},
    reasons, record,
    rights::Rights,
    time::Now,
};
use document::{
    editor::{
        AutosaveBegin, AutosaveScope, DocumentOrigin, EditorController, HistoryLimits, Opening,
        SaveBegin, SaveTarget, SaveTicket,
    },
    model::{
        identity::ProjectIdentity,
        knowledge::{Knowledge, KnowledgeRevision, Question},
        project::Project,
    },
};
use operations::Access;
use protocol::{
    ClientId, ConnectorId, EventNumber, FileState, InputVersions, JobId, ProjectId, Refusal,
    RefusalCode, Revision, SessionId, VariantId,
};
use std::{
    sync::{Arc, OnceLock, Weak, atomic::AtomicU64},
    time::{Duration, SystemTime},
};

/// Полная власть над сессией. Есть она только у программы, которая сессию завела.
#[derive(Clone)]
pub struct Host(Session);

/// Почему чужих правок сейчас не берут.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NoEdits {
    /// Программа заканчивает.
    Ending,
    /// Человек закрывает этот проект или открывает другой, и чем это кончится, ещё не решено: просьбу стоит повторить.
    Parting,
}

/// Рукоятка, которая сессию не держит.
#[derive(Clone, Default)]
pub struct WeakHost(Weak<Shared>);

impl WeakHost {
    /// `None` — сессию уже закрыли.
    pub fn upgrade(&self) -> Option<Host> {
        Some(Host(Session(self.0.upgrade()?)))
    }
}

/// Проект, с которым сессия начинает или на который переходит.
#[derive(Debug)]
pub struct Opened {
    pub document: Project,
    pub origin: DocumentOrigin,
}

impl Opened {
    /// Проект, у которого файла ещё нет.
    pub const fn new(document: Project) -> Self {
        Self {
            document,
            origin: DocumentOrigin::New,
        }
    }
}

/// Какую работу, которой нет в файле, можно потерять, открывая другой проект.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MayLose {
    Nothing,
    /// Ту, что была в этой версии: о ней человека спросили. Вышла следующая — о ней он ещё не знает.
    Version(Revision),
    Anything,
}

/// Настройки сессии. Умолчаний здесь нет: их хранит владелец настроек.
#[derive(Clone, Debug)]
pub struct Settings {
    pub hub: HubLimits,
    pub session: SessionLimits,
    pub history: HistoryLimits,
}

/// Каким по счёту в этой сессии открыт проект. По нему отличают ответы о нынешнем от опоздавших ответов о прежнем.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProjectTurn(pub(super) u64);

/// Ответы, которые принесла служба. Считала она в стороне, и ответить тем временем могла другая: поэтому рядом с набором лежит
/// снимок, от которого та считала, и в документ идёт только разница между ними.
#[derive(Clone, Debug)]
pub struct Learned {
    pub about: ProjectTurn,
    /// Что было известно, когда служба взялась за дело.
    pub seen: Knowledge,
    /// Тот же набор вместе с её ответами.
    pub told: Knowledge,
}

/// Имя, под которым среди версий входа работы лежит номер проекта.
const PROJECT_INPUT: &str = "project";

/// Работа, которая назвала свой документ или версии входов, считает для него. Проект — тоже её вход: результат для прежнего в
/// новый не ложится. `project` — каким по счёту он открыт.
pub(super) fn name_inputs(order: &mut JobOrder, project: u64) {
    let has_inputs = order.input.is_some() || !order.versions.is_empty();
    if has_inputs && order.result == ResultIs::ForItsProject {
        order.versions.insert(PROJECT_INPUT.to_owned(), project);
    }
}

impl Inside {
    fn replace(&mut self, opening: Opening, project: ProjectId, now: Now) {
        let former = self.editor.open(opening);
        self.spent.leave(former);
        self.enter_world(project, now);
        record::opened(self.revision());
    }

    /// Нынешний набор ответов. `None` — проект, о котором спрашивают, уже закрыт.
    fn known_about(&self, about: ProjectTurn) -> Option<Knowledge> {
        let is_current = self.world.number == about.0;
        is_current.then(|| self.editor.knowledge().clone())
    }

    /// Не сменился ли набор с тех пор, как его видели с версией `seen`.
    fn knows_as_of(&self, about: ProjectTurn, seen: KnowledgeRevision) -> bool {
        self.world.number == about.0 && self.editor.knowledge().revision() == seen
    }

    fn learn(&mut self, knowledge: Knowledge) {
        let former = self.editor.knowledge().clone();
        self.editor.learn(knowledge);
        self.spent.leave(former);
    }

    fn begin_writing(&mut self, ticket: SaveTicket, cause: Cause) {
        let version = self.current();
        self.writing.insert(ticket, Writing { version, cause });
    }
}

fn name_of(identity: ProjectIdentity) -> Result<ProjectId, Refusal> {
    let name = ProjectId::new(identity.id.to_string());
    name.map_err(|_| Refusal::new(RefusalCode::Malformed))
}

impl Host {
    /// Заводит сессию. `session` — личность этого запуска, у другого она обязана быть другой.
    pub fn open_session(
        session: SessionId,
        opened: Opened,
        settings: Settings,
        ports: Ports,
    ) -> Result<Self, Refusal> {
        let Opened { document, origin } = opened;
        let identity = identity_of(&origin, &ports);
        let blank = Project::new(document.settings());
        let mut editor = EditorController::with_history(blank, settings.history);
        drop(editor.open(Opening::of(document, origin, Some(identity))));
        while let Some(chore) = editor.next_chore() {
            editor.accept(chore.work());
        }
        drop(editor.take_leftovers());
        let hub = Hub::new(session, settings.hub);
        let inside = Inside::new(hub, editor, settings.session, name_of(identity)?);
        Ok(Self(Session(Arc::new(Shared {
            lock: Lock::new(inside),
            ports,
            capabilities: OnceLock::new(),
            names_given: AtomicU64::new(0),
        }))))
    }

    /// Рукоятка для клиентов и адаптеров.
    pub fn session(&self) -> Session {
        self.0.clone()
    }

    /// Открывает другой проект вместо нынешнего. Жесты сняты, прежние версии и ключи повтора к новому не относятся, каждый
    /// клиент узнаёт об этом разрывом.
    pub fn open(&self, opened: Opened) -> Result<ProjectId, Refusal> {
        self.open_losing(opened, MayLose::Anything)
    }

    /// То же, но не дороже, чем разрешили. Смотрят на это под тем же замком, под которым проект меняют: правка, на которую уже
    /// ответили квитанцией, без спроса не пропадёт.
    pub fn open_losing(&self, opened: Opened, may_lose: MayLose) -> Result<ProjectId, Refusal> {
        self.open_if(opened, |inside| {
            let is_kept = matches!(
                inside.file_state(),
                FileState::Saved | FileState::NeverSaved
            );
            match may_lose {
                MayLose::Nothing => is_kept,
                MayLose::Version(known) => is_kept || inside.revision() == known,
                MayLose::Anything => true,
            }
        })
    }

    fn open_if(
        &self,
        opened: Opened,
        may_replace: impl FnOnce(&Inside) -> bool,
    ) -> Result<ProjectId, Refusal> {
        let Opened { document, origin } = opened;
        let identity = identity_of(&origin, &self.0.0.ports);
        let project = name_of(identity)?;
        let name = project.clone();
        // Не открыли — непригодившийся документ отпустят здесь, а не под замком.
        let mut opening = Some(Opening::of(document, origin, Some(identity)));
        let is_open = self.0.within(|inside, now| {
            let opening = opening.take_if(|_| may_replace(inside));
            let is_open = opening.is_some();
            if let Some(opening) = opening {
                inside.replace(opening, name, now);
            }
            is_open
        });
        if !is_open {
            return Err(Refusal::new(RefusalCode::NotAllowedHere).because(reasons::PROJECT_UNSAVED));
        }
        self.0.tidy_all();
        Ok(project)
    }

    /// Подтверждённый документ, каков он сейчас. Записи этим не начинают: так берут копию на крайний случай.
    pub fn confirmed(&self) -> Project {
        self.0
            .within(|inside, _| inside.editor.confirmed_document().clone())
    }

    /// Подтверждённое на этот миг: по нему считают то, что дольше одной просьбы, например экспорт.
    pub fn frozen(&self, variant: VariantId) -> Result<Frozen, Refusal> {
        super::check_variant(variant)?;
        Ok(self.0.within(|inside, _| inside.frozen()))
    }

    /// Лежит ли проект в файле таким, какой он сейчас.
    pub fn file_state(&self) -> FileState {
        self.0.within(|inside, _| inside.file_state())
    }

    /// Рукоятка, которая сессию не держит: порту программы, который сам живёт внутри неё.
    pub fn weak(&self) -> WeakHost {
        WeakHost(Arc::downgrade(&self.0.0))
    }

    /// Начинает запись в файл: пишут подтверждённое, без чьих-либо жестов. `None` — запись уже идёт. `cause` — кто попросил:
    /// его назовут, когда файл запишут.
    pub fn begin_save(&self, target: SaveTarget, cause: Cause) -> Option<SaveBegin> {
        // Личность для копии берут заранее: под замком порт не спрашивают. Не понадобилась — не жалко.
        let copy = self.0.0.ports.identities.fresh();
        self.0.within(|inside, _| {
            let begin = inside.editor.begin_save_naming(target, Some(copy))?;
            inside.begin_writing(begin.ticket, cause);
            Some(begin)
        })
    }

    pub fn begin_autosave(&self, scope: AutosaveScope) -> Option<AutosaveBegin> {
        self.0.within(|inside, _| {
            let begin = inside.editor.begin_autosave(scope)?;
            if let AutosaveBegin::Project(begin) = &begin {
                inside.begin_writing(begin.ticket, Cause::kernel());
            }
            Some(begin)
        })
    }

    /// Файл записан. `false` — запись была не о том: проект уже другой или её успели отменить.
    pub fn complete_save(&self, ticket: SaveTicket, written_at: SystemTime) -> bool {
        let is_own = self.0.within(|inside, now| {
            let is_own = inside.editor.accept_save(ticket, written_at);
            // Счёт номеров дописывают молча: человек сохранял раньше.
            if let Some(written) = inside.writing.remove(&ticket).filter(|_| is_own) {
                let identity = inside.editor.identity();
                if let Some(Ok(project)) = identity.map(name_of) {
                    inside.world.project = project;
                }
                let Writing { version, cause } = written;
                record::saved(version.revision, &cause);
                inside.tell_saved(version, cause, now);
            }
            is_own
        });
        self.0.tidy();
        is_own
    }

    /// Программа увидела, что в файл проекта сейчас не записать, или что беда прошла (`None`). `reason` — имя из словаря
    /// причин. Клиенты узнают об этом событием, а кто пришёл позже — из обстановки.
    pub fn tell_file_trouble(&self, reason: Option<&'static str>) {
        self.0
            .within(|inside, now| inside.tell_file_trouble(reason, now));
    }

    pub fn fail_save(&self, ticket: SaveTicket) -> bool {
        let is_own = self.0.within(|inside, _| {
            inside.writing.remove(&ticket);
            inside.editor.refuse_save(ticket)
        });
        self.0.tidy();
        is_own
    }

    /// Пришли ответы служб. Тот, чьей просьбе их не хватало, узнаёт, когда дождался всех. `false` — они о проекте, которого
    /// уже нет: номера в новом свои, и чужие ответы к ним не относятся.
    pub fn learn(&self, learned: &Learned) -> bool {
        loop {
            let known = self.0.within(|inside, _| inside.known_about(learned.about));
            let Some(known) = known else {
                return false;
            };
            let joined = known.joined_by(&learned.seen, &learned.told);
            let has_learned = self.0.within(|inside, _| {
                let is_same = inside.knows_as_of(learned.about, known.revision());
                if is_same {
                    inside.learn(joined);
                } else {
                    inside.spent.leave(joined);
                }
                is_same
            });
            // Не вышло — за это время ответила другая служба. Стоять на месте все сразу здесь не могут.
            if has_learned {
                self.0.tell_who_waited();
                return true;
            }
        }
    }

    /// Который проект открыт сейчас.
    pub fn project_turn(&self) -> ProjectTurn {
        self.0.within(|inside, _| ProjectTurn(inside.world.number))
    }

    /// Чего ждут просьбы клиентов: службы считают это в первую очередь.
    pub fn awaited(&self) -> Vec<Question> {
        self.0.within(|inside, _| inside.awaited_questions())
    }

    /// Права, которые владелец записал в прошлый раз.
    pub fn load_rights(&self, connector: &ConnectorId, rights: Rights) -> Result<(), Refusal> {
        self.0
            .within(|inside, now| inside.hub.load_rights(connector, rights, now))
    }

    /// Права коннектора с этого мига. То, что держалось на отобранном, обрывается сразу.
    pub fn set_rights(&self, connector: &ConnectorId, rights: Rights) {
        self.0.within(|inside, now| {
            inside.hub.set_rights_by_program(connector, rights, now);
        });
    }

    /// Владелец поменял настройки. Уже выданное не отбирается.
    pub fn set_limits(&self, hub: HubLimits, session: SessionLimits) {
        self.0.within(|inside, _| {
            inside.hub.set_limits(hub);
            inside.limits = session;
        });
    }

    /// Открыто ли клиенту это право в этом месте прямо сейчас. Порт программы спрашивает так о той части ответа, без которой
    /// остальное всё равно отдаст: путь в настройке без права на него просто не показывают.
    pub fn lets(&self, client: ClientId, access: Access) -> bool {
        self.0.lets(client, access)
    }

    /// Новость, о которой знает только программа: показ, судьба кадра, замер.
    pub fn publish(&self, news: News) -> EventNumber {
        self.0.within(|inside, now| inside.hub.publish(news, now))
    }

    /// Закрывает всё, чему вышел срок, доделывает отложенное и говорит, сколько можно спать. Зовёт сторож — один поток
    /// программы: `ear.wait_for_news(host.tick())` в цикле.
    pub fn tick(&self) -> Option<Duration> {
        self.0.within(|inside, now| inside.hub.tick(now));
        self.0.tidy_all();
        self.0.within(|inside, now| {
            let next = inside.hub.next_deadline();
            inside.promised = next;
            next.map(|next| next.saturating_sub(now.running))
        })
    }

    /// Будит сторожа раньше обещанного срока.
    pub fn ear_for_tick(&self) -> Ear {
        self.0.within(|inside, _| inside.hub.ear_for_tick())
    }

    pub fn ear_for_executors(&self) -> Ear {
        self.0.within(|inside, _| inside.hub.ear_for_executors())
    }

    /// Программа заводит работу сама.
    pub fn order_job(&self, mut order: JobOrder) -> Result<JobId, Refusal> {
        self.0.within(|inside, now| {
            name_inputs(&mut order, inside.world.number);
            inside.hub.order_own_job(order, now)
        })
    }

    pub fn start_next_job(&self, kinds: &[&str]) -> Option<JobRun> {
        self.0
            .within(|inside, now| inside.hub.start_next_job(kinds, now))
    }

    pub fn start_job(&self, job: JobId) -> Result<JobRun, Refusal> {
        self.0.within(|inside, now| inside.hub.start_job(job, now))
    }

    pub fn report_job(&self, run: &JobRun, report: Report) {
        self.0
            .within(|inside, now| inside.hub.report_job(run, report, now));
    }

    pub fn pause_job(&self, run: &JobRun) -> Result<(), Refusal> {
        self.0.within(|inside, now| inside.hub.pause_job(run, now))
    }

    pub fn resume_job(&self, run: &JobRun) -> Result<(), Refusal> {
        self.0.within(|inside, now| inside.hub.resume_job(run, now))
    }

    /// Работа закончена. `current` — нынешние версии входов: разошлись с заказанными — результат уже не о том. Проект среди
    /// них сверяет сама сессия.
    pub fn finish_job(&self, run: JobRun, outcome: Outcome, current: &InputVersions) -> Settled {
        let mut current = current.clone();
        self.0.within(|inside, now| {
            current.insert(PROJECT_INPUT.to_owned(), inside.world.number);
            inside.hub.finish_job(run, outcome, &current, now)
        })
    }

    /// То же, когда работа посчитала ответы службы: документ узнаёт их, только если результат принят, и под тем же замком.
    pub fn finish_job_learning(
        &self,
        run: JobRun,
        outcome: Outcome,
        current: &InputVersions,
        learned: &Learned,
    ) -> Settled {
        let mut current = current.clone();
        let mut finishing = Some((run, outcome));
        loop {
            let known = self.0.within(|inside, _| inside.known_about(learned.about));
            let joined = known.map(|known| {
                let joined = known.joined_by(&learned.seen, &learned.told);
                (known.revision(), joined)
            });
            let settled = self.0.within(|inside, now| {
                let is_current = |(seen, _): &(KnowledgeRevision, Knowledge)| {
                    inside.knows_as_of(learned.about, *seen)
                };
                let is_current = joined.as_ref().map(is_current);
                // Набор сводили с прежним, а проект ещё тот же: сводят заново.
                if is_current == Some(false) && inside.world.number == learned.about.0 {
                    inside.spent.leave(joined);
                    return None;
                }
                let (run, outcome) = finishing.take()?;
                current.insert(PROJECT_INPUT.to_owned(), inside.world.number);
                let settled = if is_current == Some(true) {
                    inside.hub.finish_job(run, outcome, &current, now)
                } else {
                    // Ответы о проекте, которого нет, не нужны, какие бы версии работа ни назвала.
                    inside.hub.finish_job_for_nothing(run, outcome, now)
                };
                match joined {
                    Some((_, joined)) if settled == Settled::Accepted => inside.learn(joined),
                    late => inside.spent.leave(late),
                }
                Some(settled)
            });
            if let Some(settled) = settled {
                if settled == Settled::Accepted {
                    self.0.tell_who_waited();
                }
                return settled;
            }
        }
    }

    /// С этого мига чужим клиентам отвечают отказом, а всё, что подтвердили раньше, в документе уже есть: последней записи никого не
    /// догонять. Владелец правит и дальше.
    pub fn refuse_edits(&self, why: NoEdits) {
        self.0.within(|inside, _| inside.no_edits.insert(why));
    }

    /// Этой причины больше нет.
    pub fn accept_edits(&self, why: NoEdits) {
        self.0.within(|inside, _| inside.no_edits.remove(&why));
    }

    /// Упало ли ядро под замком: править такой проект нельзя, пока его не откроют заново.
    pub fn is_damaged(&self) -> bool {
        self.0.within(|inside, _| inside.is_damaged)
    }

    pub fn lock_cost(&self) -> LockCost {
        self.0.within(|inside, _| inside.cost.clone())
    }

    pub fn revision(&self) -> Revision {
        self.0.within(|inside, _| told(inside.editor.revision()))
    }
}

fn identity_of(origin: &DocumentOrigin, ports: &Ports) -> ProjectIdentity {
    let known = match origin {
        DocumentOrigin::File { identity, .. } => *identity,
        DocumentOrigin::New | DocumentOrigin::Rescued => None,
    };
    known.unwrap_or_else(|| ProjectIdentity::new(ports.identities.fresh()))
}
