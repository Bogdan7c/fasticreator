//! Настоящая сессия на столе у проверки: часы в руках, порты подставные, проект маленький и понятный.
use super::{allow, connector, guest, limits};
use document::{
    editor::HistoryLimits,
    model::{
        fixtures::{Fixture, FixtureId},
        identity::{IdentitySource, ProjectId as Identity},
        project::Project,
    },
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{
    num::{NonZeroU32, NonZeroU64},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

pub const MAIN: VariantId = VariantId(1);

/// Дольше этого к точке остановки не идут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Часы, которые идут, только когда велят, и умеют остановить того, кто на них посмотрел. Сессия смотрит на них перед каждым
/// входом под замок, поэтому остановить её можно в любом месте, ни разу не засыпая.
#[derive(Debug, Default)]
pub struct Hands {
    seconds: AtomicU64,
    gate: Mutex<Gate>,
    moved: Condvar,
}

#[derive(Debug, Default)]
struct Gate {
    /// Поток, за которым следят, и сколько взглядов ему осталось.
    watched: Option<(std::thread::ThreadId, u32)>,
    is_stopped: bool,
}

impl Hands {
    pub fn pass(&self, seconds: u64) {
        self.seconds.fetch_add(seconds, Ordering::SeqCst);
    }

    /// Этот поток остановится, когда посмотрит на часы ещё `looks` раз: перед таким по счёту входом под замок.
    pub fn stop_me_before_entry(&self, looks: u32) {
        let mut gate = self.gate.lock().unwrap();
        gate.watched = Some((std::thread::current().id(), looks));
    }

    /// Ждёт, пока тот поток остановится. Стоит он, пока жив ответ: упала проверка — отпустят и его.
    pub fn wait_until_stopped(&self) -> Stopped<'_> {
        let gate = self.gate.lock().unwrap();
        let (gate, waited) = self
            .moved
            .wait_timeout_while(gate, PATIENCE, |gate| !gate.is_stopped)
            .unwrap();
        drop(gate);
        assert!(!waited.timed_out(), "до точки остановки никто не дошёл");
        Stopped(self)
    }

    fn look(&self) {
        let mut gate = self.gate.lock().unwrap();
        let Some((thread, left)) = &mut gate.watched else {
            return;
        };
        if *thread != std::thread::current().id() {
            return;
        }
        *left -= 1;
        if *left > 0 {
            return;
        }
        gate.is_stopped = true;
        self.moved.notify_all();
        drop(self.moved.wait_while(gate, |gate| gate.is_stopped).unwrap());
    }
}

/// Поток, который остановили. Отпускают его, бросив это.
#[must_use = "брошенное сразу отпустит остановленного"]
pub struct Stopped<'a>(&'a Hands);

impl Stopped<'_> {
    /// Отпускает до следующей остановки: перед таким по счёту входом.
    pub fn go_until_entry(self, looks: u32) {
        let mut gate = self.0.gate.lock().unwrap();
        if let Some((_, left)) = &mut gate.watched {
            *left = looks;
        }
        gate.is_stopped = false;
        self.0.moved.notify_all();
        drop(gate);
        std::mem::forget(self);
    }
}

impl Drop for Stopped<'_> {
    fn drop(&mut self) {
        let mut gate = self.0.gate.lock().unwrap();
        *gate = Gate::default();
        self.0.moved.notify_all();
    }
}

impl Clock for Hands {
    fn now(&self) -> Now {
        self.look();
        super::at(self.seconds.load(Ordering::SeqCst))
    }
}

#[derive(Debug, Default)]
pub struct Counted(AtomicU64);

impl IdentitySource for Counted {
    fn fresh(&self) -> Identity {
        let number = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        Identity::from_random(u128::from(number))
    }
}

/// Стол: сессия, окно владельца и часы.
pub struct Desk {
    pub host: Host,
    pub session: Session,
    pub window: Link,
    pub clock: Arc<Hands>,
}

pub fn session_limits() -> SessionLimits {
    SessionLimits {
        attempts: NonZeroU32::new(16).unwrap(),
        conflicts_told: 16,
        objects_told: 2,
        awaited_per_client: 4,
        chores_at_once: 8,
        commands_in_edit: 100,
        variants: 16,
        largest_message_bytes: 1 << 20,
        largest_piece_bytes: NonZeroU64::new(1 << 16).unwrap(),
        requests_at_once: 8,
    }
}

pub fn settings() -> Settings {
    Settings {
        hub: HubLimits {
            operations: OperationLimits {
                answers: 10_000,
                ..limits().operations
            },
            events: EventLimits {
                waiting: std::num::NonZeroUsize::new(100_000).unwrap(),
                kept: 100_000,
            },
            ..limits()
        },
        session: session_limits(),
        history: HistoryLimits::default(),
        events_from: EventNumber(0),
        revisions_from: Revision(0),
        handles_from: 0,
    }
}

pub fn film() -> Project {
    Fixture::load(FixtureId::MixedMedia).into_project()
}

pub fn opened(document: Project) -> Opened {
    Opened::new(document)
}

impl Desk {
    pub fn new() -> Self {
        Self::with(film(), settings(), Arc::new(NothingHere))
    }

    pub fn acting(actions: Arc<dyn Actions>) -> Self {
        Self::with(film(), settings(), actions)
    }

    pub fn with(document: Project, settings: Settings, actions: Arc<dyn Actions>) -> Self {
        Self::on(document, settings, |ports| Ports { actions, ..ports })
    }

    pub fn on(document: Project, settings: Settings, ports: impl FnOnce(Ports) -> Ports) -> Self {
        Self::opening(opened(document), settings, ports)
    }

    /// Сессия, которая начинается с этого проекта, каким бы он ни был: новым или прочитанным из файла.
    pub fn opening(opened: Opened, settings: Settings, ports: impl FnOnce(Ports) -> Ports) -> Self {
        let clock = Arc::new(Hands::default());
        let ports = ports(Ports {
            clock: clock.clone(),
            files: Arc::new(DiskFiles),
            identities: Arc::new(Counted::default()),
            actions: Arc::new(NothingHere),
            resources: Arc::new(NothingHere),
            readings: Arc::new(NothingHere),
        });
        let name = SessionId::new("run-1").unwrap();
        let host = Host::open_session(name, opened, settings, ports).unwrap();
        let session = host.session();
        let window = super::arrival("Window", Standing::Owner);
        let window = session.connect(window).unwrap().link;
        Self {
            host,
            session,
            window,
            clock,
        }
    }

    /// Чужой клиент со своим коннектором и этими правами.
    pub fn join(&self, name: &str, grants: Vec<Grant>) -> Client {
        self.host
            .load_rights(&connector(name), super::rights(self.host.signed(grants)))
            .unwrap();
        self.come(name)
    }

    /// Чужой клиент, которому можно читать и править всё.
    pub fn editor(&self, name: &str) -> Client {
        self.join(name, everything())
    }

    /// Ещё одно подключение через уже известный коннектор.
    pub fn come(&self, name: &str) -> Client {
        let joined = self
            .session
            .connect(super::arrival(name, guest(name)))
            .unwrap();
        Client::new(self.session.clone(), joined.link)
    }

    /// Окно, которое говорит тем же языком, что и чужие.
    pub fn owner(&self) -> Client {
        Client::new(self.session.clone(), self.window)
    }

    pub fn document(&self) -> Project {
        self.session.view(self.window).unwrap().confirmed
    }

    pub fn revision(&self) -> Revision {
        self.host.revision()
    }
}

pub fn everything() -> Vec<Grant> {
    Right::ALL.iter().copied().map(allow).collect()
}

/// Клиент за каналом: шлёт просьбы и разбирает ответы. Каждый ответ проходит дорогу через текст, как в жизни.
#[derive(Clone)]
pub struct Client {
    pub session: Session,
    pub link: Link,
}

impl Client {
    pub fn new(session: Session, link: Link) -> Self {
        Self { session, link }
    }

    pub fn id(&self) -> ClientId {
        self.link.client()
    }

    pub fn ask(&self, request: Request) -> ServerMessage {
        let text = serde_json::to_string(&request).unwrap();
        let request = serde_json::from_str(&text).unwrap();
        let answer = self.session.handle(self.link, RequestId(7), request);
        let text = serde_json::to_string(&answer).unwrap();
        let back: ServerMessage = serde_json::from_str(&text).unwrap();
        assert_eq!(back, answer, "ответ не пережил дороги");
        answer
    }

    pub fn revision(&self) -> Revision {
        self.situation().revision
    }

    pub fn situation(&self) -> Situation {
        match self.ask(Request::Situation) {
            ServerMessage::Situation { situation, .. } => *situation,
            other => panic!("ждали положения дел: {other:?}"),
        }
    }

    pub fn edit(&self, edit: Edit) -> Result<Receipt, Refusal> {
        receipt(self.ask(Request::Edit(edit)))
    }

    /// Связь оборвалась, и клиент вернулся под своим номером.
    #[must_use]
    pub fn comes_back(&self, name: &str) -> Self {
        self.session.disconnect(self.link);
        self.returns(name)
    }

    /// То же, когда связь уже оборвана.
    #[must_use]
    pub fn returns(&self, name: &str) -> Self {
        let arrival = super::arrival(name, guest(name));
        let session = SessionId::new("run-1").unwrap();
        let arrival = super::comes_back(arrival, &session, self.id());
        let joined = self.session.connect(arrival).unwrap();
        assert_eq!(joined.welcomed, Welcomed::Back);
        assert_eq!(joined.link.client(), self.id());
        Self::new(self.session.clone(), joined.link)
    }

    /// Правит от нынешней версии.
    pub fn send(&self, key: &str, commands: Vec<Command>) -> Result<Receipt, Refusal> {
        self.edit(package(key, self.revision(), commands))
    }

    pub fn undo(&self, key: &str, expected: Revision) -> Result<Receipt, Refusal> {
        receipt(self.ask(Request::Undo {
            operation: super::operation(key),
            variant: MAIN,
            expected,
        }))
    }

    pub fn redo(&self, key: &str, expected: Revision) -> Result<Receipt, Refusal> {
        receipt(self.ask(Request::Redo {
            operation: super::operation(key),
            variant: MAIN,
            expected,
        }))
    }

    pub fn read(&self, query: &str, input: Value) -> Result<PageOf, Refusal> {
        self.read_as(query, input, DocumentState::Confirmed, None)
    }

    pub fn read_as(
        &self,
        query: &str,
        input: Value,
        state: DocumentState,
        at: Option<Revision>,
    ) -> Result<PageOf, Refusal> {
        let read = Read {
            query: query.to_owned(),
            input,
            place: Place::root(MAIN),
            state,
            at,
            page: None,
        };
        match self.ask(Request::Read(read)) {
            ServerMessage::Page { page, .. } => Ok(page),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали чтения: {other:?}"),
        }
    }

    pub fn gesture(&self, step: GestureStep) -> Result<Preview, Refusal> {
        match self.ask(Request::Gesture(step)) {
            ServerMessage::Preview { preview, .. } => Ok(preview),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали пробы: {other:?}"),
        }
    }

    pub fn begin(&self, gesture: u64) -> Result<Preview, Refusal> {
        self.begin_from(gesture, self.revision())
    }

    pub fn begin_from(&self, gesture: u64, expected: Revision) -> Result<Preview, Refusal> {
        self.gesture(GestureStep::Begin {
            gesture: GestureId(gesture),
            expected,
            place: Place::root(MAIN),
        })
    }

    pub fn show(
        &self,
        gesture: u64,
        number: u64,
        commands: Vec<Command>,
    ) -> Result<Preview, Refusal> {
        self.gesture(GestureStep::Show {
            gesture: GestureId(gesture),
            number,
            commands,
        })
    }

    pub fn commit(&self, gesture: u64, number: u64, key: &str) -> Result<Receipt, Refusal> {
        receipt(self.ask(Request::Gesture(GestureStep::Commit {
            gesture: GestureId(gesture),
            number,
            operation: super::operation(key),
        })))
    }

    pub fn act(&self, key: &str, action: &str, input: Value) -> Result<Value, Refusal> {
        self.act_seeing(EventNumber(0), key, action, input)
    }

    /// Действие, решённое после события `seen`.
    pub fn act_seeing(
        &self,
        seen: impl Into<Option<EventNumber>>,
        key: &str,
        action: &str,
        input: Value,
    ) -> Result<Value, Refusal> {
        let action = Action {
            operation: super::operation(key),
            seen: seen.into(),
            action: action.to_owned(),
            input,
        };
        match self.ask(Request::Act(action)) {
            ServerMessage::Done { output, .. } => Ok(output),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали итога действия: {other:?}"),
        }
    }

    pub fn listen(&self, topics: &[Topic]) {
        self.listen_after(topics, None);
    }

    pub fn listen_after(&self, topics: &[Topic], after: Option<EventNumber>) {
        let answer = self.ask(Request::Subscribe(Subscribe {
            topics: topics.to_vec(),
            after,
        }));
        assert!(
            matches!(answer, ServerMessage::Subscribed { .. }),
            "{answer:?}"
        );
    }

    pub fn hear(&self) -> Batch {
        self.session.read_events(self.link, usize::MAX).unwrap()
    }

    pub fn news(&self) -> Vec<EventBody> {
        let batch = self.hear();
        batch
            .events
            .iter()
            .map(|event| event.body.clone())
            .collect()
    }

    /// Прозрачность клипа, какой её читает этот клиент.
    pub fn opacity(&self, clip: &str) -> f64 {
        let clip = self.read("object.get", json!({ "object": clip })).unwrap();
        clip.items["look"]["opacity"].as_f64().unwrap()
    }
}

/// Описание действия для подставной программы.
pub fn capability(id: &str, kind: CapabilityKind, rights: Vec<Right>) -> Capability {
    Capability {
        id: id.to_owned(),
        kind,
        summary: "Проверка.".to_owned(),
        input: json!({}),
        output: json!({}),
        rights,
        rights_by_input: Vec::new(),
        acts_on: ActsOn::OneVariant,
        history: HistoryEffect::None,
        can_cancel: kind == CapabilityKind::Job,
        refusals: Vec::new(),
    }
}

pub fn receipt(answer: ServerMessage) -> Result<Receipt, Refusal> {
    match answer {
        ServerMessage::Receipt { receipt, .. } => Ok(receipt),
        ServerMessage::Refused { refusal, .. } => Err(refusal),
        other => panic!("ждали квитанции: {other:?}"),
    }
}

pub fn package(key: &str, expected: Revision, commands: Vec<Command>) -> Edit {
    Edit {
        operation: super::operation(key),
        place: Place::root(MAIN),
        expected,
        reads: Vec::new(),
        commands,
        mode: EditMode::Apply,
        label: None,
    }
}

pub fn command(op: &str, input: Value) -> Command {
    Command {
        op: op.to_owned(),
        input,
        created_as: None,
    }
}

pub fn fade(clip: &str, opacity: f64) -> Command {
    command(
        "clip.set_look",
        json!({ "clip": clip, "look": { "opacity": opacity } }),
    )
}

pub fn turn(clip: &str, rotation: f64) -> Command {
    command(
        "clip.set_look",
        json!({ "clip": clip, "look": { "rotation": rotation } }),
    )
}

pub fn mark(at: f64) -> Command {
    command("marker.add", json!({ "at": format!("{at}s") }))
}

/// Клипы проекта: сперва те, что с картинкой.
pub fn clips(document: &Project) -> Vec<String> {
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    let clips = clips.filter(|clip| clip.stream() != document::model::media::MediaKind::Audio);
    clips
        .map(|clip| format!("clip:{}", clip.id().value()))
        .collect()
}

/// Титр из монтажа.
pub fn title(desk: &Desk) -> String {
    let titles = desk.owner().read("clip.list", json!({ "kind": "text" }));
    let titles = titles.unwrap().items;
    titles[0]["clip"].as_str().unwrap().to_owned()
}

pub fn moment(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}
