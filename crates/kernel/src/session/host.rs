//! Рукоятка программы, внутри которой живёт сессия: проект, файлы, ответы служб, исполнители и сторож.
//!
//! У адаптеров её нет: чужой клиент просит о том же через [`Actions`](super::Actions), и решает за него программа.
use super::{
    Session, Shared,
    endings::{InputsNow, JobEnd},
    lock::{Lock, LockCost},
    past::Past,
    ports::Ports,
    reads::{Frozen, check_names},
    results::{Finished, JobEdit},
    saving::WorkVersion,
    state::{FIRST_WORLD, Inside, Planted, named},
};
use crate::{
    bell::Ear,
    events::News,
    hub::Hub,
    jobs::{
        Inputs, JobOrder, JobRun, NotPublished, Outcome, Overdue, PROJECT_INPUT, Report, Settled,
        Unawaited,
    },
    limits::{HubLimits, SessionLimits},
    reasons, record,
    rights::{RealPath, Rights, Ruling},
    time::Now,
};
use document::{
    editor::{DocumentOrigin, EditorController, HistoryLimits, Opening, Sprout},
    model::{
        identity::ProjectIdentity,
        ids::ClipId,
        knowledge::{Knowledge, KnowledgeRevision, Question},
        project::Project,
    },
    project_file::{SavedVariant, Variants},
};
use operations::Access;
use protocol::{
    ClientId, ConnectorId, EventNumber, FileState, Grant, InputVersions, Job, JobId, ProjectId,
    ProjectOpened, ProjectSaved, Refusal, RefusalCode, Revision, Right, SessionId, VariantId,
};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock, Weak, atomic::AtomicU64},
    time::Duration,
};

/// Полная власть над сессией. Есть она только у программы, которая сессию завела.
#[derive(Clone)]
pub struct Host(pub(super) Session);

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
    /// Главная ветка.
    pub document: Project,
    pub origin: DocumentOrigin,
    pub variants: Variants,
    /// Клипы, которые в файле держались друг за друга по кругу: их пришлось отпустить.
    pub untied: Vec<ClipId>,
}

impl Opened {
    /// Проект, у которого файла ещё нет.
    pub const fn new(document: Project) -> Self {
        Self {
            document,
            origin: DocumentOrigin::New,
            variants: Variants::NONE,
            untied: Vec::new(),
        }
    }
}

/// Согласие расстаться с открытым проектом. Дают его о том проекте, который видели: открыт уже другой — согласия на него нет, даже если
/// терять в нём нечего.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parting {
    pub project: ProjectTurn,
    pub may_lose: MayLose,
}

impl Parting {
    pub const fn losing_nothing(project: ProjectTurn) -> Self {
        Self {
            project,
            may_lose: MayLose::Nothing,
        }
    }

    pub const fn losing(project: ProjectTurn, seen: WorkVersion) -> Self {
        Self {
            project,
            may_lose: MayLose::Version(seen),
        }
    }
}

/// Какую работу, которой нет в файле, можно потерять, открывая другой проект. Согласия на любую не бывает: его дают о том, что видели.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MayLose {
    Nothing,
    /// Ту, что была к этому месту, в какой бы ветке её ни сделали: о ней человека спросили ([`Host::work_version`]). Вышла
    /// следующая правка — о ней он ещё не знает.
    Version(WorkVersion),
}

/// Настройки сессии. Умолчаний здесь нет: их хранит владелец настроек.
#[derive(Clone, Debug)]
pub struct Settings {
    pub hub: HubLimits,
    pub session: SessionLimits,
    pub history: HistoryLimits,
    /// С какого номера этот запуск считает события. Программа берёт его случайным, чтобы номер прошлого запуска сюда не
    /// попал: по нему отказывают тому, кто действует, не посмотрев на открытое после перезапуска. Не настройка.
    pub events_from: EventNumber,
    /// С какой версии документа этот запуск считает версии. Случайна по той же причине: правка по версии прошлого запуска не
    /// должна лечь на нынешнюю. В файл проекта не попадает. Не настройка.
    pub revisions_from: Revision,
    /// С какого номера считать то, что клиенты держат у себя: работы, аренды и вопросы. Случайно по той же причине: отмена
    /// старой работы не должна попасть в чужую новую. Не настройка.
    pub handles_from: u64,
}

/// Каким по счёту в этой сессии открыт проект. По нему отличают ответы о нынешнем от опоздавших ответов о прежнем: больше тот, что открыт позже.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectTurn(pub(super) u64);

impl ProjectTurn {
    /// Для него ли считала эта работа. Работа, которой до проекта нет дела, — не для него.
    pub fn is_of(self, job: &Job) -> bool {
        job.versions.get(PROJECT_INPUT) == Some(&self.0)
    }

    pub(crate) const fn number(self) -> u64 {
        self.0
    }

    /// С него сессия начинает.
    pub const FIRST: Self = Self(FIRST_WORLD);
}

impl Default for ProjectTurn {
    fn default() -> Self {
        Self::FIRST
    }
}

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

impl Inside {
    fn replace(&mut self, (opening, planted): (Opening, Planted), project: ProjectId, now: Now) {
        let main = self.branches.main_mut();
        let former = main.editor.open(opening);
        self.spent.leave(former);
        self.enter_world(project, planted, now);
        self.hub.ring_for_followers();
        record::opened(self.branches.main().revision());
    }

    /// Нынешний набор ответов. `None` — проект, о котором спрашивают, уже закрыт.
    fn known_about(&self, about: ProjectTurn) -> Option<Knowledge> {
        let is_current = self.world.number == about.0;
        is_current.then(|| self.branches.main().editor.knowledge().clone())
    }

    /// Не сменился ли набор с тех пор, как его видели с версией `seen`.
    fn knows_as_of(&self, about: ProjectTurn, seen: KnowledgeRevision) -> bool {
        let known = self.branches.main().editor.knowledge();
        self.world.number == about.0 && known.revision() == seen
    }

    pub(super) fn learn(&mut self, knowledge: Knowledge) {
        // Файлы, песни и лица у веток одни и те же, и номера у них общие: ответ о них годится всем.
        for (_, branch) in self.branches.each_mut() {
            let former = branch.editor.knowledge().clone();
            branch.editor.learn(knowledge.clone());
            self.spent.leave(former);
        }
        self.spent.leave(knowledge);
        self.hub.ring_for_followers();
    }
}

pub(super) fn name_of(identity: ProjectIdentity) -> Result<ProjectId, Refusal> {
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
        let Opened {
            document,
            origin,
            variants,
            untied,
        } = opened;
        check_names(&ports)?;
        let identity = identity_of(&origin, &ports);
        let planted = planted(variants, &origin, untied);
        let blank = Project::new(document.settings());
        let editor = EditorController::with_history(blank, settings.history);
        let mut editor = editor.counting_revisions_from(named(settings.revisions_from));
        drop(editor.open(Opening::of(document, origin, Some(identity))));
        while let Some(chore) = editor.next_chore() {
            editor.accept(chore.work());
        }
        drop(editor.take_leftovers());
        let project = name_of(identity)?;
        let mut hub = Hub::new(session, project.clone(), settings.hub);
        hub.count_events_from(settings.events_from);
        hub.count_handles_from(settings.handles_from);
        let mut inside = Inside::new(hub, (editor, settings.history), settings.session, project);
        let first = inside.world.first.event;
        inside.world.untied = planted.untied;
        // Заменять здесь ещё нечего.
        drop(
            inside
                .branches
                .plant(planted.variants, planted.origin, first),
        );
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
        self.open_if(opened, |_| Ok(()))
    }

    /// То же, но не дороже, чем разрешили. Смотрят на это под тем же замком, под которым проект меняют: правка, на которую уже
    /// ответили квитанцией, без спроса не пропадёт.
    pub fn open_losing(&self, opened: Opened, parting: Parting) -> Result<ProjectId, Refusal> {
        self.open_if(opened, |inside| {
            inside.check_world(parting.project.0)?;
            let is_kept = matches!(
                inside.file_state(),
                FileState::Saved | FileState::NeverSaved
            );
            let is_agreed = match parting.may_lose {
                MayLose::Nothing => false,
                MayLose::Version(known) => inside.branches.work_version() == known,
            };
            if is_kept || is_agreed {
                return Ok(());
            }
            let refusal =
                Refusal::new(RefusalCode::NotAllowedHere).because(reasons::PROJECT_UNSAVED);
            Err(refusal.with("work", inside.branches.work_version().0))
        })
    }

    /// Согласие расстаться со всем, что в открытом проекте есть сейчас.
    pub fn parting_with_all(&self) -> Parting {
        self.0.within(|inside, _| {
            let project = ProjectTurn(inside.world.number);
            Parting::losing(project, inside.branches.work_version())
        })
    }

    fn open_if(
        &self,
        opened: Opened,
        may_replace: impl FnOnce(&Inside) -> Result<(), Refusal>,
    ) -> Result<ProjectId, Refusal> {
        let Opened {
            document,
            origin,
            variants,
            untied,
        } = opened;
        let identity = identity_of(&origin, &self.0.0.ports);
        let planted = planted(variants, &origin, untied);
        let project = name_of(identity)?;
        let name = project.clone();
        // Не открыли — непригодившийся документ отпустят здесь, а не под замком.
        let mut opening = Some((Opening::of(document, origin, Some(identity)), planted));
        self.0.within(|inside, now| {
            may_replace(inside)?;
            if let Some(opening) = opening.take() {
                inside.replace(opening, name, now);
            }
            Ok::<_, Refusal>(())
        })?;
        self.0.tidy_all();
        Ok(project)
    }

    /// Подтверждённое в этой ветке на этот миг: по нему считают то, что дольше одной просьбы, например экспорт. `about` — проект, о котором
    /// просили: снимок другого вместо него не дают.
    pub fn frozen(&self, about: ProjectTurn, variant: VariantId) -> Result<Frozen, Refusal> {
        self.0.within(|inside, _| {
            inside.check_world(about.0)?;
            inside.frozen(variant)
        })
    }

    /// Весь проект, каким он был `ago` назад, если это было несколько секунд назад, а не раньше. Документы не копируются: снимок
    /// стоит нескольких указателей на ветку. Ветка, которую с тех пор завели, входит первой своей версией, а закрытой в нём нет.
    ///
    /// Можно звать под своим замком: сессия здесь ничего чужого не освобождает и никого не зовёт.
    pub fn whole_ago(&self, ago: Duration) -> Past {
        self.0.glance(|inside, now| inside.whole_ago(ago, now))
    }

    /// Лежит ли проект в файле таким, какой он сейчас.
    pub fn file_state(&self) -> FileState {
        self.0.within(|inside, _| inside.file_state())
    }

    /// Рукоятка, которая сессию не держит: порту программы, который сам живёт внутри неё.
    pub fn weak(&self) -> WeakHost {
        WeakHost(Arc::downgrade(&self.0.0))
    }

    /// Программа увидела, что в файл проекта сейчас не записать, или что беда прошла (`None`). `reason` — имя из словаря
    /// причин. Клиенты узнают об этом событием, а кто пришёл позже — из обстановки.
    pub fn tell_file_trouble(&self, reason: Option<&'static str>) {
        self.0
            .within(|inside, now| inside.tell_file_trouble(reason, now));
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

    /// Под какой личностью открыт проект `about` после записи. `None` — его уже сменили, и о смене расскажет разрыв.
    pub fn saved_as(&self, about: ProjectTurn) -> Option<ProjectSaved> {
        self.0.within(|inside, _| {
            (inside.world.number == about.0).then(|| ProjectSaved {
                event: inside.hub.last_event(),
                project: inside.world.project.clone(),
            })
        })
    }

    /// Что открыли вместо проекта `about` и каким событием это стало; `None` — он всё ещё открыт. Каждый проект сменяют ровно
    /// раз, поэтому ответ не меняется, сколько бы их ни открыли после: сменивший называет клиенту свою смену, а не чужую позднюю.
    pub fn replaced_with(&self, about: ProjectTurn) -> Option<ProjectOpened> {
        self.0.within(|inside, _| {
            let number = about.0.checked_sub(FIRST_WORLD)?;
            let number = usize::try_from(number).ok()?;
            inside.successors.get(number).cloned()
        })
    }

    /// Который проект открыт сейчас.
    pub fn project_turn(&self) -> ProjectTurn {
        self.0.within(|inside, _| ProjectTurn(inside.world.number))
    }

    /// Чего ждут просьбы клиентов: службы считают это в первую очередь.
    pub fn awaited(&self) -> Vec<Question> {
        self.0.within(|inside, _| inside.awaited_questions())
    }

    /// Дописывает выдачам, что ветки в них — открытого проекта. Зовут, когда владелец их назвал, и записывают уже подписанными: в другом
    /// проекте под теми же номерами чужая работа.
    pub fn signed(&self, mut grants: Vec<Grant>) -> Vec<Grant> {
        self.0.within(|inside, _| inside.hub.sign(&mut grants));
        grants
    }

    /// Права, которые владелец записал в прошлый раз. Ветки, у которых там не назван проект, они не открывают.
    pub fn load_rights(&self, connector: &ConnectorId, rights: Rights) -> Result<(), Refusal> {
        self.0
            .within(|inside, now| inside.hub.load_rights(connector, rights, now))
    }

    /// Что выходит коннектору по каждому праву: то же решение, по которому ядро отвечает на его просьбы.
    pub fn rulings(&self, connector: &ConnectorId, rights: Rights) -> Vec<Ruling> {
        self.0
            .within(|inside, _| inside.hub.rulings(connector, rights))
    }

    /// Открыта ли каждая из папок коннектора хоть для чтения или записи. Пути уже прочитаны: под замком ядра диск не трогают.
    pub fn open_folders(&self, rights: Rights, folders: &[RealPath]) -> Vec<bool> {
        self.0
            .within(|inside, _| inside.hub.open_folders(rights, folders))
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

    /// Будит исполнителя, который берётся за работы этих видов: [`Hub::ear_for_executors`](crate::Hub::ear_for_executors).
    pub fn ear_for_executors(&self, kinds: &[&str]) -> Ear {
        self.0
            .within(|inside, _| inside.hub.ear_for_executors(kinds))
    }

    /// Будит того, кто смотрит за исполнителями и сдаёт отложенное: [`Hub::ear_for_overseers`](crate::Hub::ear_for_overseers).
    pub fn ear_for_overseers(&self) -> Ear {
        self.0.within(|inside, _| inside.hub.ear_for_overseers())
    }

    /// Программа заводит работу сама.
    pub fn order_job(&self, mut order: JobOrder) -> Result<JobId, Refusal> {
        self.0.within(|inside, now| {
            order.belong_to(ProjectTurn(inside.world.number))?;
            inside.hub.order_own_job(order, now)
        })
    }

    /// Незаконченные работы этих видов по порядку, в каком их заказали: все разом, под одним замком. Исполнитель узнаёт номер работы, только
    /// взявшись за неё, а рассказать о той, что ещё ждёт, и отозвать её надо раньше. Прав здесь не сверяют: внутреннее чтение, и клиенту из него
    /// отдают лишь то, что ему и так видно.
    pub fn unfinished_jobs(&self, kinds: &[&str]) -> Vec<Job> {
        self.0
            .within(|inside, now| inside.hub.unfinished_jobs(kinds, now))
    }

    pub fn start_next_job(&self, kinds: &[&str]) -> Option<JobRun> {
        self.0
            .within(|inside, now| inside.hub.start_next_job(kinds, now))
    }

    pub fn start_job(&self, job: JobId) -> Result<JobRun, Refusal> {
        self.0.within(|inside, now| inside.hub.start_job(job, now))
    }

    /// Перед шагом, который не отменить (файл в папку человека): не отобрали ли к этому мигу право, на котором идёт работа, и не
    /// отменили ли её.
    pub fn is_still_wanted(&self, run: &JobRun) -> bool {
        self.0
            .within(|inside, now| inside.hub.is_still_wanted(run, now))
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
        self.0.within(|inside, now| {
            let current = Inputs::Now {
                versions: current,
                project: Some(ProjectTurn(inside.world.number)),
            };
            inside.hub.settle_job(run, outcome, current, now)
        })
    }

    /// То же, когда входы считает сама служба: сверяют их и кончают работу под одним замком, поэтому правка между ними не проскочит. Вместе с
    /// итогом работа может принести ответы для всех служб.
    pub fn finish_job_with(&self, run: JobRun, end: &JobEnd<'_>) -> Settled {
        self.0.finish_with(run, end)
    }

    /// Готовый файл пора ставить на место. Можно — входы сверены, а велят остановиться теперь — файл, который уже встаёт, всё равно встанет; дальше либо
    /// [`end_publishing`](Self::end_publishing), либо сам конец работы. Нельзя — готовое никому не нужно, и чем работа кончится, сказано в отказе.
    pub fn begin_publishing(
        &self,
        run: &JobRun,
        inputs: &InputsNow<'_>,
    ) -> Result<(), NotPublished> {
        self.0.begin_publishing(run, inputs)
    }

    /// Файлов несколько, и один уже на месте: можно ли ставить следующий. Спрашивают перед каждым: терпение смотрителя на каждый своё.
    pub fn begin_next_file(&self, run: &JobRun) -> Result<(), NotPublished> {
        self.0
            .within(|inside, now| inside.hub.begin_next_file(run, now))
    }

    /// Эта часть готового на месте. Работа продолжается, а если тем временем велели остановиться — останавливается.
    pub fn end_publishing(&self, run: &JobRun) {
        self.0
            .within(|inside, now| inside.hub.end_publishing(run, now));
    }

    /// Готовое, которое не взяли сразу, несут снова. С этого мига зависшему диску молчать опять нельзя.
    pub fn bring_job_again(&self, run: &JobRun) {
        self.0
            .within(|inside, now| inside.hub.bring_job_again(run, now));
    }

    /// Файл, до которого дошла работа. Куда ведёт путь, узнают здесь, в потоке исполнителя, и сразу сверяют право заказчика: при заказе диска
    /// не касались. Открывают и называют в правке только то, что ответили.
    ///
    /// Владельца велено спрашивать — отказ приходит с вопросом: заказать ещё раз можно, когда он ответит.
    pub fn enter_file(&self, run: &JobRun, right: Right, path: &str) -> Result<RealPath, Refusal> {
        self.0.enter_file(run, right, path)
    }

    /// Файл, который работа сделала сама: чужого в нём нет, и назвать его в правке она вправе, не спрашивая. Путь сверят буква в букву.
    pub fn own_file(&self, run: &JobRun, file: PathBuf) {
        self.0
            .within(|inside, _| inside.hub.add_own_file(run, file));
    }

    /// То же, когда итог работы — правка документа. Пакет выходит обычной транзакцией от имени заказчика и под тем же замком, под
    /// которым принимают работу: не бывает ни правки без итога, ни итога без правки. Сам расчёт к этому мигу закончен, а пакет
    /// готовят вне замка.
    pub fn finish_job_editing(&self, run: JobRun, edit: &JobEdit<'_>) -> Finished {
        self.0.finish_editing(run, edit)
    }

    /// С этого мига чужим клиентам отвечают отказом, а всё, что подтвердили раньше, в документе уже есть: последней записи никого не
    /// догонять. Владелец правит и дальше.
    pub fn refuse_edits(&self, why: NoEdits) {
        self.0.within(|inside, _| inside.no_edits.insert(why));
    }

    /// Этой причины больше нет.
    pub fn accept_edits(&self, why: NoEdits) {
        self.0.within(|inside, _| {
            // Готовые итоги работ тоже ждали, чем это кончится. Окно зовёт сюда каждый кадр, и будить без перемены некого.
            if inside.no_edits.remove(&why) {
                inside.hub.ring_for_overseers();
            }
        });
    }

    /// Программа заканчивает, и исполнять работы этих видов больше некому: идущим велено остановиться, стоящие в очереди кончились, а
    /// заказ, который составляли в этот миг, получит отказ. Обратного хода нет.
    pub fn close_jobs(&self, kinds: &[&str]) {
        self.0
            .within(|inside, now| inside.hub.close_jobs(kinds, now));
    }

    /// Делать такое сейчас некому: все исполнители зависли. Стоящее в очереди кончается этим отказом, а не ждёт вечно, и заказ, который
    /// составляли в этот миг, получит его же. Начатого не трогают.
    pub fn turn_away_jobs(&self, kinds: &[&str], why: &Refusal) {
        self.0
            .within(|inside, now| inside.hub.turn_away_jobs(kinds, why, now));
    }

    /// Исполнители вернулись, и такие работы снова берут. После [`close_jobs`](Self::close_jobs) — уже нет.
    pub fn take_jobs_again(&self, kinds: &[&str]) {
        self.0.within(|inside, _| inside.hub.take_jobs_again(kinds));
    }

    /// Кончилась ли эта работа. Исполнитель её при этом мог и не уйти: завис вместе с диском.
    pub fn is_job_over(&self, job: JobId) -> bool {
        self.0.within(|inside, _| inside.hub.is_job_over(job))
    }

    /// Исполнитель, которому велено остановиться, не отвечает: чтение зависло вместе с диском. Работа кончается без него, а то, что он
    /// принесёт позже, никому уже не нужно. `overdue` — чего от него не дождались: сдвинулась она с того места — с ней ничего не делают.
    pub fn stop_waiting_for_job(&self, job: JobId, overdue: Overdue) -> Unawaited {
        self.0
            .within(|inside, now| inside.hub.stop_waiting_for_job(job, overdue, now))
    }

    /// Упало ли ядро под замком: править такой проект нельзя, пока его не откроют заново.
    pub fn is_damaged(&self) -> bool {
        self.0.within(|inside, _| inside.is_damaged)
    }

    pub fn lock_cost(&self) -> LockCost {
        self.0.within(|inside, _| inside.cost.clone())
    }

    /// Самая поздняя версия проекта, в какой бы ветке она ни вышла.
    pub fn revision(&self) -> Revision {
        self.0.within(|inside, _| inside.branches.latest())
    }

    pub(super) fn inside<T>(&self, quick: impl FnOnce(&mut Inside) -> T) -> T {
        self.0.within(|inside, _| quick(inside))
    }

    pub(super) fn fresh_identity(&self) -> document::model::identity::ProjectId {
        self.0.0.ports.identities.fresh()
    }
}

/// Приводит в порядок ветки, прочитанные из файла. Это обход документов: зовут вне замка.
fn planted(variants: Variants, origin: &DocumentOrigin, untied: Vec<ClipId>) -> Planted {
    let list = variants.list.into_iter().map(|own| SavedVariant {
        base: Sprout::tidied_base(own.base),
        document: Sprout::tidied(own.document),
        ..own
    });
    Planted {
        variants: Variants {
            list: list.collect(),
            ..variants
        },
        origin: *origin,
        untied: untied.into(),
    }
}

fn identity_of(origin: &DocumentOrigin, ports: &Ports) -> ProjectIdentity {
    let known = match origin {
        DocumentOrigin::File { identity, .. } => *identity,
        DocumentOrigin::New | DocumentOrigin::Rescued => None,
    };
    known.unwrap_or_else(|| ProjectIdentity::new(ports.identities.fresh()))
}
