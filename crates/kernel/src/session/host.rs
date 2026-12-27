//! Рукоятка программы, внутри которой живёт сессия: проект, файлы, ответы служб, исполнители и сторож.
//!
//! У адаптеров её нет: чужой клиент просит о том же через [`Actions`](super::Actions), и решает за него программа.
use super::{
    MAIN, Session, Shared,
    lock::{Lock, LockCost},
    ports::Ports,
    state::{Awaited, Inside, Wanted, told},
};
use crate::{
    bell::Ear,
    events::{Cause, News},
    hub::Hub,
    jobs::{JobOrder, JobRun, Outcome, Report, Settled},
    limits::{HubLimits, SessionLimits},
    record,
    rights::Rights,
    time::Now,
};
use document::{
    editor::{
        AutosaveBegin, AutosaveScope, Basis, DocumentOrigin, EditorController, GestureDraft,
        HistoryLimits, Opening, SaveBegin, SaveTarget, SaveTicket,
    },
    model::{
        identity::ProjectIdentity,
        knowledge::{Knowledge, Question},
        project::Project,
    },
};
use operations::Stage;
use protocol::{
    ConnectorId, EventBody, EventNumber, InputVersions, JobId, ProjectId, Refusal, RefusalCode,
    Revision, SessionId,
};
use std::{
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime},
};

/// Полная власть над сессией. Есть она только у программы, которая сессию завела.
#[derive(Clone)]
pub struct Host(Session);

/// Проект, с которым сессия начинает или на который переходит.
#[derive(Debug)]
pub struct Opened {
    pub document: Project,
    pub origin: DocumentOrigin,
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

/// Имя, под которым среди версий входа работы лежит номер проекта.
const PROJECT_INPUT: &str = "project";

impl Inside {
    /// Работа, которая назвала версии своих входов, считает для документа. Проект — тоже её вход: результат для прежнего в
    /// новый не ложится.
    pub fn name_inputs(&self, versions: &mut InputVersions) {
        if !versions.is_empty() {
            self.name_project(versions);
        }
    }

    fn name_project(&self, versions: &mut InputVersions) {
        versions.insert(PROJECT_INPUT.to_owned(), self.world.number);
    }

    fn replace(&mut self, opening: Opening, project: ProjectId, now: Now) {
        let former = self.editor.open(opening);
        self.spent.push(Box::new(former));
        self.enter_world(project, now);
        record::opened(self.revision());
    }

    /// Жест, подтверждение которого ждёт ответов.
    fn awaited_draft(&self, awaited: &Awaited) -> Option<GestureDraft> {
        let Wanted::Gesture(gesture) = awaited.wanted else {
            return None;
        };
        let mut hands = self.hands.iter();
        let (author, _) =
            hands.find(|(_, hand)| hand.client == awaited.client && hand.gesture == gesture)?;
        self.editor.gesture_draft(*author)
    }

    fn learn(&mut self, knowledge: Knowledge) {
        let former = self.editor.knowledge().clone();
        self.editor.learn(knowledge);
        self.spent.push(Box::new(former));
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
            drop(editor.accept(chore.work()));
        }
        let hub = Hub::new(session, settings.hub);
        let inside = Inside::new(hub, editor, settings.session, name_of(identity)?);
        Ok(Self(Session(Arc::new(Shared {
            lock: Lock::new(inside),
            ports,
            capabilities: OnceLock::new(),
        }))))
    }

    /// Рукоятка для клиентов и адаптеров.
    pub fn session(&self) -> Session {
        self.0.clone()
    }

    /// Открывает другой проект вместо нынешнего. Жесты сняты, прежние версии и ключи повтора к новому не относятся, каждый
    /// клиент узнаёт об этом разрывом.
    pub fn open(&self, opened: Opened) -> Result<ProjectId, Refusal> {
        let Opened { document, origin } = opened;
        let identity = identity_of(&origin, &self.0.0.ports);
        let project = name_of(identity)?;
        let opening = Opening::of(document, origin, Some(identity));
        let name = project.clone();
        self.0
            .within(|inside, now| inside.replace(opening, name, now));
        self.0.tidy_all();
        Ok(project)
    }

    /// Начинает запись в файл: пишут подтверждённое, без чьих-либо жестов. `None` — запись уже идёт.
    pub fn begin_save(&self, target: SaveTarget) -> Option<SaveBegin> {
        // Личность для копии берут заранее: под замком порт не спрашивают. Не понадобилась — не жалко.
        let copy = self.0.0.ports.identities.fresh();
        self.0.within(|inside, _| {
            let begin = inside.editor.begin_save_naming(target, Some(copy))?;
            let revision = inside.revision();
            inside.writing.insert(begin.ticket, revision);
            Some(begin)
        })
    }

    pub fn begin_autosave(&self, scope: AutosaveScope) -> Option<AutosaveBegin> {
        self.0.within(|inside, _| {
            let begin = inside.editor.begin_autosave(scope)?;
            if let AutosaveBegin::Project(begin) = &begin {
                let revision = inside.revision();
                inside.writing.insert(begin.ticket, revision);
            }
            Some(begin)
        })
    }

    /// Файл записан. `false` — запись была не о том: проект уже другой или её успели отменить.
    pub fn complete_save(&self, ticket: SaveTicket, written_at: SystemTime) -> bool {
        let is_own = self.0.within(|inside, now| {
            let is_own = inside.editor.accept_save(ticket, written_at);
            // Счёт номеров дописывают молча: человек сохранял раньше.
            if let Some(revision) = inside.writing.remove(&ticket).filter(|_| is_own) {
                let identity = inside.editor.identity();
                if let Some(Ok(project)) = identity.map(name_of) {
                    inside.world.project = project;
                }
                inside.tell_saved(revision, now);
                record::saved(revision);
            }
            is_own
        });
        self.0.tidy();
        is_own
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
    pub fn learn(&self, about: ProjectTurn, knowledge: Knowledge) -> bool {
        let is_current = self.0.within(|inside, _| {
            let is_current = inside.world.number == about.0;
            if is_current {
                inside.learn(knowledge);
            } else {
                inside.spent.push(Box::new(knowledge));
            }
            is_current
        });
        if is_current {
            self.tell_who_waited();
        }
        is_current
    }

    /// Который проект открыт сейчас.
    pub fn project_turn(&self) -> ProjectTurn {
        self.0.within(|inside, _| ProjectTurn(inside.world.number))
    }

    /// Чего ждут просьбы клиентов: службы считают это в первую очередь.
    pub fn awaited(&self) -> Vec<Question> {
        self.0.within(|inside, _| {
            let mut questions: Vec<Question> = Vec::new();
            for asked in inside.awaited.iter().flat_map(|one| &one.questions) {
                if !questions.contains(asked) {
                    questions.push(*asked);
                }
            }
            questions
        })
    }

    /// Пробует каждую ждущую просьбу на нынешних ответах. Проба — та же, что решит и судьбу самой правки, поэтому «дождались»
    /// не бывает преждевременным.
    fn tell_who_waited(&self) {
        let (waiting, document, knowledge) = self.0.within(|inside, _| {
            let waiting = inside.awaited.iter();
            let waiting = waiting.map(|one| (one.clone(), inside.awaited_draft(one)));
            let waiting: Vec<_> = waiting.collect();
            let editor = &inside.editor;
            let document = editor.confirmed_document().clone();
            (waiting, document, editor.knowledge().clone())
        });
        let is_ready = |wanted: &Wanted, draft: Option<GestureDraft>| match wanted {
            Wanted::Edit { place, commands } => {
                let stage = Stage {
                    snapshot: &document,
                    place: *place,
                    variant: MAIN,
                    basis: Basis::Final(&knowledge),
                };
                let done = operations::perform(stage, commands);
                !done.is_err_and(|refusal| refusal.code == RefusalCode::NotReady)
            }
            // Жеста уже нет — ждать больше нечего.
            Wanted::Gesture(_) => draft.is_none_or(|draft| draft.check_answers().is_ok()),
        };
        for (one, draft) in waiting {
            // Упала проба — упадёт и правка: пусть клиент узнает об этом от неё.
            let is_ready = super::lock::shielded(|| is_ready(&one.wanted, draft)).unwrap_or(true);
            if !is_ready {
                continue;
            }
            self.0.within(|inside, now| {
                let known = inside.awaited.iter();
                let mut known = known
                    .enumerate()
                    .filter(|(_, own)| own.client == one.client && own.operation == one.operation);
                let Some((at, _)) = known.next() else {
                    return;
                };
                inside.awaited.remove(at);
                let body = EventBody::AnswersReady {
                    to: one.client,
                    waited: one.operation.clone(),
                };
                inside.hub.publish(News::new(Cause::kernel(), body), now);
            });
        }
    }

    /// Права, которые владелец записал в прошлый раз.
    pub fn load_rights(&self, connector: &ConnectorId, rights: Rights) -> Result<(), Refusal> {
        self.0
            .within(|inside, now| inside.hub.load_rights(connector, rights, now))
    }

    /// Владелец поменял настройки. Уже выданное не отбирается.
    pub fn set_limits(&self, hub: HubLimits, session: SessionLimits) {
        self.0.within(|inside, _| {
            inside.hub.set_limits(hub);
            inside.limits = session;
        });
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
            inside.name_inputs(&mut order.versions);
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
        self.finish(run, outcome, current, None)
    }

    /// То же, когда работа посчитала ответы службы: документ узнаёт их, только если результат принят, и под тем же замком.
    pub fn finish_job_learning(
        &self,
        run: JobRun,
        outcome: Outcome,
        current: &InputVersions,
        learned: Knowledge,
    ) -> Settled {
        self.finish(run, outcome, current, Some(learned))
    }

    fn finish(
        &self,
        run: JobRun,
        outcome: Outcome,
        current: &InputVersions,
        learned: Option<Knowledge>,
    ) -> Settled {
        let mut current = current.clone();
        let has_learned = learned.is_some();
        let settled = self.0.within(|inside, now| {
            inside.name_project(&mut current);
            let settled = inside.hub.finish_job(run, outcome, &current, now);
            match learned {
                Some(learned) if settled == Settled::Accepted => inside.learn(learned),
                Some(late) => inside.spent.push(Box::new(late)),
                None => {}
            }
            settled
        });
        if has_learned && settled == Settled::Accepted {
            self.tell_who_waited();
        }
        settled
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
        DocumentOrigin::New => None,
    };
    known.unwrap_or_else(|| ProjectIdentity::new(ports.identities.fresh()))
}
