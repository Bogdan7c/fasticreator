//! Ряд служб под настоящей сессией: работы не мешают друг другу, падение не роняет ряд, а конец у каждой свой.
use super::{
    fake::{Gate, NoCard, examine_by_name, spoken_film},
    *,
};
use crate::{
    engine::models::fake::FakeModels,
    export::{ExportDesk, fake::FakeRunner},
    model::{
        ids::{MediaId, TrackId},
        knowledge::Knowledge,
        project::{Project, TrackState},
        sound_mix::Volume,
        time::Time,
    },
    session::{
        ClientSettings, EnginePorts, ProgramPorts, connect_window,
        project::{Errands, ProjectActions},
    },
    test_support::TempDir,
};
use document::editor::EditorCommand;
use kernel::{Arrival, DiskFiles, Link, Opened, Rights, Standing};
use model_store::{Presence, StoreError};
use protocol::{
    Action, ActsOn, ClientKind, ClientName, ConnectorId, Decision, Grant, Greeting, HistoryEffect,
    Job, JobId, JobState, OperationId, Priority, Request, RequestId, Right, Scope, ServerMessage,
};
use serde_json::json;
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

const HOLDER: &str = "edgetam";
const EDGE: &str = "vitmatte-small-composition-1k";

/// Служба, которая сама не кончает никогда: слушает монтаж, пока он звучит так же.
struct Listening;

impl craft::Craft for Listening {
    type Input = serde_json::Map<String, Value>;
    type Errand = TrackId;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "sound.listen",
            summary: "Слушает, пока не остановят.",
            occupation: craft::Occupation::Helpers,
            rights: &[Right::ReadProject],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Default::default(),
            refusals: &[],
        }
    }

    fn order(
        &self,
        _: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<TrackId>, Refusal> {
        let frozen = asking.frozen()?;
        let track = frozen.document.tracks()[0].id();
        Ok(craft::Ordered::about(frozen, track))
    }

    fn inputs(&self, track: &TrackId, document: &Project, _: &Knowledge) -> craft::Inputs {
        let track = document.track(*track);
        let volume = track.map(|track| track.mix().volume.db().to_bits());
        craft::Inputs::of(volume.map(|volume| ("volume".to_owned(), volume)))
    }

    fn make(&self, _: &TrackId, underway: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        while !underway.should_stop() {
            underway.report_in_loop(0.5);
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(craft::Made::Told(Default::default()))
    }
}

/// Служба, которая падает, сверяя вход: при заказе он ещё сходился.
#[derive(Default)]
struct Stumbling {
    is_counted: std::sync::atomic::AtomicBool,
}

impl craft::Craft for Stumbling {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "sound.stumble",
            summary: "Падает на сверке.",
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        let is_counted = self.is_counted.load(std::sync::atomic::Ordering::SeqCst);
        assert!(!is_counted, "так падает сверка");
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), _: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        self.is_counted
            .store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(craft::Made::Told(Default::default()))
    }
}

/// Служба, которая не слышит веления остановиться, пока её не отпустят.
struct Deaf {
    gate: Gate,
}

impl craft::Craft for Deaf {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "sound.ignore",
            summary: "Не останавливается.",
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), _: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        self.gate.pass();
        Ok(craft::Made::Told(Default::default()))
    }
}

/// Служба, которой нужна видеокарта: берётся за дело, когда та свободна, и рисует, пока её держат у ворот.
struct Drawing {
    gate: Gate,
    /// Сколько раз она бралась рисовать.
    drawn: Arc<AtomicUsize>,
}

/// Столько рука должна быть спокойна, прежде чем [`Drawing`] начнёт.
const CALM: Duration = Duration::from_millis(1);

impl craft::Craft for Drawing {
    type Input = serde_json::Map<String, Value>;
    type Errand = TrackId;

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "frame.prepare",
            summary: "Ждёт видеокарту.",
            ..Listening.described()
        }
    }

    fn order(
        &self,
        input: Self::Input,
        asking: &Asking<'_>,
    ) -> Result<craft::Ordered<TrackId>, Refusal> {
        // Она рисует впрок: того, чего ждут, она пропускает вперёд.
        Ok(craft::Ordered {
            priority: Priority::Background,
            ..Listening.order(input, asking)?
        })
    }

    fn inputs(&self, track: &TrackId, document: &Project, known: &Knowledge) -> craft::Inputs {
        Listening.inputs(track, document, known)
    }

    fn make(&self, _: &TrackId, underway: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        if underway.wait_until_free(CALM) {
            self.drawn.fetch_add(1, Ordering::SeqCst);
            self.gate.pass();
        }
        // Остановленной работе ответ не важен: кончится она отменой.
        Ok(craft::Made::Told(Default::default()))
    }
}

/// Служба, заказ которой составляют долго: стоит у ворот раньше, чем получит номер работы.
struct Pondering {
    gate: Gate,
}

impl craft::Craft for Pondering {
    type Input = serde_json::Map<String, Value>;
    type Errand = ();

    fn described(&self) -> craft::Described {
        craft::Described {
            id: "sound.ponder",
            summary: "Долго думает над заказом.",
            occupation: craft::Occupation::Files,
            ..Listening.described()
        }
    }

    fn order(&self, _: Self::Input, asking: &Asking<'_>) -> Result<craft::Ordered<()>, Refusal> {
        self.gate.pass();
        Ok(craft::Ordered::about(asking.frozen()?, ()))
    }

    fn inputs(&self, (): &(), _: &Project, _: &Knowledge) -> craft::Inputs {
        craft::Inputs::none("ей нечего читать")
    }

    fn make(&self, (): &(), underway: &underway::Underway<'_>) -> Result<craft::Made, Refusal> {
        while !underway.should_stop() {
            underway.wait_for_news();
        }
        Ok(craft::Made::Told(Default::default()))
    }
}

struct Bench {
    host: Host,
    engine: EnginePorts,
    owner: Link,
    models: FakeModels,
    media: MediaId,
    track: TrackId,
    /// Ворота, у которых стоит заказ [`Pondering`].
    thinks: Gate,
    /// Ворота, у которых стоит работа [`Drawing`].
    draws: Gate,
    drawn: Arc<AtomicUsize>,
    /// Ворота, у которых стоит работа [`Deaf`].
    ignores: Gate,
    asked: std::cell::Cell<u32>,
}

impl Bench {
    fn new() -> Self {
        Self::with(|_| ())
    }

    /// `change` подменяет инструменты.
    fn with(change: impl FnOnce(&mut Tools)) -> Self {
        Self::within(ClientSettings::default(), change)
    }

    fn within(limits: ClientSettings, change: impl FnOnce(&mut Tools)) -> Self {
        let desk = ExportDesk::new(Box::new(FakeRunner::default()), limits.exports_kept());
        let models = FakeModels::default();
        let mut tools = fake::tools(Arc::new(NoCard::default()), &desk);
        tools.models = Arc::new(models.clone());
        change(&mut tools);
        let mut engine = EnginePorts::new(tools.clone(), desk, &limits);
        let mut services = all();
        services.push(Arc::new(Of(Listening)));
        services.push(Arc::new(Of(Stumbling::default())));
        let (thinks, draws, ignores) = (Gate::default(), Gate::default(), Gate::default());
        let drawn = Arc::<AtomicUsize>::default();
        services.push(Arc::new(Of(Drawing {
            gate: draws.clone(),
            drawn: Arc::clone(&drawn),
        })));
        services.push(Arc::new(Of(Deaf {
            gate: ignores.clone(),
        })));
        services.push(Arc::new(Of(Pondering {
            gate: thinks.clone(),
        })));
        engine.works = Works::of(services, tools);
        let (project, media, track) = spoken_film();
        let actions = ProjectActions::new(Default::default(), Arc::<Errands>::default());
        let host = crate::session::start(
            Opened::new(project),
            &limits,
            Default::default(),
            Arc::new(actions),
            &engine,
            ProgramPorts::default(),
        );
        let host = host.unwrap();
        engine.start_works(&host, &limits).unwrap();
        Self {
            owner: connect_window(&host.session()).unwrap().link,
            host,
            engine,
            models,
            media,
            track,
            thinks,
            draws,
            drawn,
            ignores,
            asked: Default::default(),
        }
    }

    fn guest(&self, name: &str, rights: &[Right]) -> Link {
        let connector = ConnectorId::new(name).unwrap();
        let grants = rights.iter().map(|right| Grant {
            right: *right,
            decision: Decision::Allow,
            scope: Scope::default(),
        });
        let rights = Rights::read(&DiskFiles, grants.collect());
        self.host.load_rights(&connector, rights).unwrap();
        let joined = self.host.session().connect(Arrival {
            greeting: Greeting {
                version: protocol::VERSION,
                name: ClientName::new(name).unwrap(),
                resume: None,
                deliveries: Vec::new(),
            },
            standing: Standing::Guest(connector),
            kind: ClientKind::Program,
            deliveries: Vec::new(),
        });
        joined.unwrap().link
    }

    fn acts(&self, link: Link, action: &str, input: Value) -> Result<Value, Refusal> {
        self.asked.set(self.asked.get() + 1);
        let session = self.host.session();
        let request = Request::Act(Action {
            operation: OperationId::new(format!("ask-{}", self.asked.get())).unwrap(),
            seen: Some(session.view(self.owner).unwrap().event),
            action: action.to_owned(),
            input,
        });
        match session.handle(link, RequestId(1), request) {
            ServerMessage::Done { output, .. } => Ok(output),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали ответа: {other:?}"),
        }
    }

    fn orders(&self, link: Link, action: &str, input: Value) -> JobId {
        let told = self.acts(link, action, input).unwrap();
        JobId(told["job"].as_u64().unwrap())
    }

    fn job(&self, id: JobId) -> Job {
        self.host.session().job(self.owner, id).unwrap()
    }

    fn wait(&self, id: JobId, what: &str, is_so: impl Fn(&JobState) -> bool) -> JobState {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let state = self.job(id).state;
            if is_so(&state) {
                return state;
            }
            assert!(
                Instant::now() < deadline,
                "не дождались: {what}, а {state:?}"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn ended(&self, id: JobId) -> JobState {
        self.wait(id, "конца", JobState::is_over)
    }

    /// Правка человека.
    fn person(&self, command: EditorCommand) {
        let place = crate::model::project::Place::MAIN;
        self.host
            .session()
            .apply(self.owner, place, command)
            .unwrap();
    }

    fn turns_down(&self) {
        let volume = Volume::from_db(-3.0);
        self.person(EditorCommand::SetTrackState {
            track: self.track,
            state: TrackState::Volume(volume),
        });
    }

    fn document(&self) -> Project {
        self.host.session().view(self.owner).unwrap().confirmed
    }

    fn master(&self) -> f64 {
        self.document().settings().audio().master().db()
    }

    fn relink(&self, path: &str) -> Value {
        json!({ "media": format!("media:{}", self.media.value()), "path": path })
    }
}

fn reason(refusal: &Refusal) -> &str {
    refusal.reason.as_deref().unwrap()
}

fn why(state: &JobState) -> &str {
    match state {
        JobState::Failed { refusal } => reason(refusal),
        other => panic!("ждали неудачи: {other:?}"),
    }
}

fn podcast() -> Value {
    json!({ "loudness": -16.0 })
}

fn is_running(state: &JobState) -> bool {
    matches!(state, JobState::Running { .. })
}

/// Файл, чтение которого виснет: труба, в которую никто не пишет. Прервать такое не может ни FFmpeg, ни программа.
#[cfg(unix)]
struct DeadDisk {
    folder: TempDir,
}

#[cfg(unix)]
impl DeadDisk {
    fn new(name: &str, files: &[&str]) -> Self {
        let folder = TempDir::new(name);
        for file in files {
            let made = std::process::Command::new("mkfifo")
                .arg(folder.file(file))
                .status();
            assert!(made.unwrap().success());
        }
        Self { folder }
    }

    fn file(&self, name: &str) -> String {
        self.folder.file(name).to_str().unwrap().to_owned()
    }

    /// Диск ожил: чтение кончается, пусть и ничем.
    fn wakes(&self, name: &str) {
        let pipe = std::fs::OpenOptions::new()
            .write(true)
            .open(self.file(name));
        drop(pipe.unwrap());
    }
}

/// Чтение зависло намертво. Отменённая работа кончается без него, следующую замену проверяет новый поток, а очнувшийся прежний в монтаже
/// ничего не трогает.
#[cfg(unix)]
#[test]
fn a_dead_disk_does_not_hold_the_row() {
    let disk = DeadDisk::new("dead-disk", &["dead.wav"]);
    let limits = ClientSettings {
        stuck_seconds: 1,
        ..ClientSettings::default()
    };
    let bench = Bench::within(limits, |_| ());
    let dead = bench.relink(&disk.file("dead.wav"));
    let stuck = bench.orders(bench.owner, relink::RELINK, dead);
    bench.wait(stuck, "начала", is_running);
    let next = bench.relink(fake::voice().to_str().unwrap());
    let next = bench.orders(bench.owner, relink::RELINK, next);
    let session = bench.host.session();
    session.cancel_job(bench.owner, stuck).unwrap();
    assert!(matches!(bench.ended(next), JobState::Done { .. }));
    assert_eq!(bench.job(stuck).state, JobState::Cancelled);
    let after = bench.host.revision();
    disk.wakes("dead.wav");
    // Очнувшийся поток ушёл: на его месте уже другой, а работ этого рода по-прежнему идёт по одной.
    bench.thinks.open();
    let endless = bench.orders(bench.owner, "sound.ponder", json!({}));
    bench.wait(endless, "начала", is_running);
    let last = bench.relink(fake::voice().to_str().unwrap());
    let last = bench.orders(bench.owner, relink::RELINK, last);
    std::thread::sleep(Duration::from_millis(100));
    let state = bench.job(last).state;
    assert!(matches!(state, JobState::Queued { .. }), "{state:?}");
    session.cancel_job(bench.owner, endless).unwrap();
    assert!(matches!(bench.ended(last), JobState::Done { .. }));
    let now = bench.host.revision();
    assert_eq!(now, after, "та же замена ничего не меняет");
}

/// Отмена прерывает и чтение, которое идёт, но медленно: терпение ряда здесь ни при чём, файл бросает сам разбор.
#[cfg(unix)]
#[test]
fn a_slow_file_is_dropped_by_its_reader() {
    let slow = media_engine::test_support::SlowFile::new("relink");
    let limits = ClientSettings {
        stuck_seconds: 3_600,
        ..ClientSettings::default()
    };
    let bench = Bench::within(limits, |tools| {
        tools.examine = examine_files(Time::ZERO);
    });
    let relinking = bench.relink(slow.path().to_str().unwrap());
    let relinking = bench.orders(bench.owner, relink::RELINK, relinking);
    bench.wait(relinking, "начала", is_running);
    let session = bench.host.session();
    // Дать разбору увязнуть: остановить его раньше, чем он открыл файл, было бы просто.
    std::thread::sleep(Duration::from_millis(50));
    let began = Instant::now();
    session.cancel_job(bench.owner, relinking).unwrap();
    assert_eq!(bench.ended(relinking), JobState::Cancelled);
    assert!(began.elapsed() < PATIENCE / 6);
}

/// Заменить можно лишь одного. Зависли двое разного рода, и второго заменять некем — пока первый не отзовётся и не освободит место. На выходе
/// зависших не ждут вовсе.
#[cfg(unix)]
#[test]
fn a_freed_place_goes_to_those_who_lack_hands() {
    let disk = DeadDisk::new("freed-place", &["dead.wav"]);
    let limits = ClientSettings {
        stuck_seconds: 1,
        stuck_replaced: 1,
        ..ClientSettings::default()
    };
    let mut bench = Bench::within(limits, |_| ());
    let session = bench.host.session();
    let hang = |action: &str, input| {
        let stuck = bench.orders(bench.owner, action, input);
        bench.wait(stuck, "начала", is_running);
        session.cancel_job(bench.owner, stuck).unwrap();
        assert_eq!(bench.ended(stuck), JobState::Cancelled);
    };
    hang(relink::RELINK, bench.relink(&disk.file("dead.wav")));
    hang("sound.ignore", json!({}));
    let deadline = Instant::now() + PATIENCE;
    let listens = || bench.acts(bench.owner, "sound.listen", json!({}));
    while let Ok(told) = listens() {
        let job = JobId(told["job"].as_u64().unwrap());
        session.cancel_job(bench.owner, job).unwrap();
        assert!(Instant::now() < deadline, "отказа так и нет");
    }
    assert_eq!(reason(&listens().unwrap_err()), reasons::EXECUTORS_STUCK);
    disk.wakes("dead.wav");
    let listening = loop {
        if let Ok(told) = listens() {
            break JobId(told["job"].as_u64().unwrap());
        }
        assert!(Instant::now() < deadline, "место досталось не им");
        std::thread::sleep(Duration::from_millis(5));
    };
    bench.wait(listening, "начала", is_running);
    let began = Instant::now();
    bench.engine.close();
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "зависшего не ждут"
    );
    bench.ignores.open();
}

/// Новых потоков заводят не без конца. Все зависли — заказ получает отказ, а не место в очереди, которой никто не занимается; очнулся хоть
/// один — берут снова.
#[cfg(unix)]
#[test]
fn a_row_without_hands_says_so() {
    let files = ["one.wav", "two.wav"];
    let disk = DeadDisk::new("no-hands", &files);
    let limits = ClientSettings {
        stuck_seconds: 1,
        stuck_replaced: 1,
        ..ClientSettings::default()
    };
    let bench = Bench::within(limits, |_| ());
    for file in files {
        let stuck = bench.relink(&disk.file(file));
        let stuck = bench.orders(bench.owner, relink::RELINK, stuck);
        bench.wait(stuck, "начала", is_running);
        let session = bench.host.session();
        session.cancel_job(bench.owner, stuck).unwrap();
        assert_eq!(bench.ended(stuck), JobState::Cancelled);
    }
    let usual = bench.relink(fake::voice().to_str().unwrap());
    let deadline = Instant::now() + PATIENCE;
    let refused = loop {
        // Место освобождают чуть позже, чем кончается работа.
        match bench.acts(bench.owner, relink::RELINK, usual.clone()) {
            Err(refusal) => break refusal,
            Ok(_) => assert!(Instant::now() < deadline, "отказа так и нет"),
        }
    };
    assert_eq!(reason(&refused), reasons::EXECUTORS_STUCK);
    let fetching = bench.acts(bench.owner, models::FETCH, json!({ "models": [HOLDER] }));
    assert!(fetching.is_ok(), "остальные роды занятости ни при чём");
    disk.wakes("two.wav");
    let taken = loop {
        match bench.acts(bench.owner, relink::RELINK, usual.clone()) {
            Ok(told) => break JobId(told["job"].as_u64().unwrap()),
            Err(_) => assert!(Instant::now() < deadline, "руки так и не вернулись"),
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(matches!(bench.ended(taken), JobState::Done { .. }));
    disk.wakes("one.wav");
}

/// Просьбу окна составляют в стороне: пока её служба думает, окно свободно, а просьба уже видна. Передумали раньше, чем работа получила
/// номер, — она отменяется, как только его получит.
#[test]
fn the_window_does_not_wait_for_its_order() {
    let bench = Bench::new();
    let session = bench.host.session();
    let mut ear = session.ear(bench.owner).unwrap();
    let clerk = Clerk::new(session.clone(), bench.owner, ear.waker());
    let ask = |action: &str| {
        clerk.ask(Action {
            operation: OperationId::new(format!("window-{action}")).unwrap(),
            seen: Some(session.view(bench.owner).unwrap().event),
            action: action.to_owned(),
            input: json!({}),
        })
    };
    let ticket = ask("sound.ponder");
    bench.thinks.wait_for_work();
    let state = |ticket: &Ticket| ticket.state(&session, bench.owner);
    assert_eq!(state(&ticket), JobState::Queued { ahead: None });
    assert_eq!(ticket.job(), None);
    ticket.give_up(&session, bench.owner);
    assert_eq!(state(&ticket), JobState::Cancelled);
    bench.thinks.open();
    let first = JobId(1);
    let deadline = Instant::now() + PATIENCE;
    while session.job(bench.owner, first).is_err() {
        assert!(Instant::now() < deadline, "заказ так и не дошёл");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(bench.ended(first), JobState::Cancelled);

    // Отказ приходит той же дорогой, и окно о нём будят.
    while ear.has_news() {}
    let refused = ask("sound.no_such_service");
    while !state(&refused).is_over() {
        assert!(ear.wait_for_news(PATIENCE), "об отказе не сказали");
    }
    assert_eq!(why(&state(&refused)), reasons::ACTION_UNKNOWN);
}

/// Просьбы, которые зависли, копятся не без конца.
#[test]
fn stuck_orders_do_not_pile_up() {
    let bench = Bench::new();
    let session = bench.host.session();
    let waker = session.ear(bench.owner).unwrap().waker();
    let clerk = Clerk::new(session.clone(), bench.owner, waker);
    let ask = |number: usize| {
        clerk.ask(Action {
            operation: OperationId::new(format!("window-{number}")).unwrap(),
            seen: Some(session.view(bench.owner).unwrap().event),
            action: "sound.ponder".to_owned(),
            input: json!({}),
        })
    };
    let tickets: Vec<_> = (0..64).map(ask).collect();
    let state = |ticket: &Ticket| ticket.state(&session, bench.owner);
    let is_refused = |ticket: &&Ticket| state(ticket).is_over();
    let refused = tickets.iter().filter(is_refused).count();
    assert!((1..64).contains(&refused), "{refused}");
    assert_eq!(why(&state(&tickets[63])), reasons::EXECUTORS_STUCK);
    bench.thinks.open();
    let deadline = Instant::now() + PATIENCE;
    while tickets[0].job().is_none() {
        assert!(Instant::now() < deadline, "заказ так и не дошёл");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Окно, в котором ничего не происходит уже минуту.
fn still() -> attention::Sight {
    attention::Sight {
        at: Duration::from_secs(60),
        version: 1,
        is_in_hand: false,
        is_playing: false,
        awaits_frame: false,
        looked_at: Default::default(),
    }
}

/// Тяжёлая работа стоит на паузе, пока идёт показ, и встаёт со своей рукой: будят её сразу, как только показ кончился, а не когда выйдет
/// срок. Отменить её можно и во сне.
#[test]
fn a_heavy_work_sleeps_until_the_card_is_free() {
    let mut watched = None;
    let bench = Bench::with(|tools| {
        let desk = ExportDesk::new(Box::new(FakeRunner::default()), 1);
        // Словам окна верят дольше, чем длится проверка: проснуться по сроку здесь нельзя.
        tools.attention = attention::Attention::trusting(desk, PATIENCE * 10);
        watched = Some(tools.attention.clone());
    });
    let attention = watched.unwrap();
    let playing = || attention::Sight {
        is_playing: true,
        ..still()
    };
    attention.watch(playing());
    let drawing = bench.orders(bench.owner, "frame.prepare", json!({}));
    let is_paused = |state: &JobState| *state == JobState::Paused;
    bench.wait(drawing, "паузы", is_paused);
    attention.watch(still());
    bench.draws.wait_for_work();
    let state = bench.job(drawing).state;
    assert!(is_running(&state), "пауза кончилась: {state:?}");
    bench.draws.open();
    assert!(matches!(bench.ended(drawing), JobState::Done { .. }));

    attention.watch(attention::Sight {
        is_in_hand: true,
        ..still()
    });
    let drawing = bench.orders(bench.owner, "frame.prepare", json!({}));
    bench.wait(drawing, "паузы", is_paused);
    let session = bench.host.session();
    session.cancel_job(bench.owner, drawing).unwrap();
    assert_eq!(bench.ended(drawing), JobState::Cancelled);

    // Пока работа спала, вход стал другим: проснувшись, она уходит, а не рисует прежнее.
    attention.watch(playing());
    let drawing = bench.orders(bench.owner, "frame.prepare", json!({}));
    bench.wait(drawing, "паузы", is_paused);
    bench.turns_down();
    attention.watch(still());
    assert_eq!(bench.ended(drawing), JobState::Outdated);
    assert_eq!(
        bench.drawn.load(Ordering::SeqCst),
        1,
        "рисовала лишь первая"
    );
}

/// Работа впрок уступает очередь той, которую заказали позже, но ждут.
#[test]
fn what_is_waited_for_goes_before_work_ahead() {
    let bench = Bench::new();
    let session = bench.host.session();
    let busy = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(busy, "начала", is_running);
    let ahead = bench.orders(bench.owner, "frame.prepare", json!({}));
    let awaited = bench.orders(bench.owner, "sound.ignore", json!({}));
    session.cancel_job(bench.owner, busy).unwrap();
    bench.ignores.wait_for_work();
    let state = bench.job(ahead).state;
    assert!(matches!(state, JobState::Queued { .. }), "{state:?}");
    bench.ignores.open();
    assert!(matches!(bench.ended(awaited), JobState::Done { .. }));
    bench.draws.open();
    assert!(matches!(bench.ended(ahead), JobState::Done { .. }));
}

/// Отменённое скачивание уходит не сразу: оно ждёт ответа сети. Второй заказ той же модели ждёт его, а не получает отказ, что папка занята.
#[test]
fn an_order_waits_until_a_cancelled_download_is_gone() {
    let bench = Bench::new();
    bench.models.leave_slowly();
    let input = json!({ "models": [HOLDER] });
    let first = bench.orders(bench.owner, models::FETCH, input.clone());
    bench.models.wait_for(HOLDER);
    let session = bench.host.session();
    session.cancel_job(bench.owner, first).unwrap();
    assert_eq!(bench.ended(first), JobState::Cancelled);
    let second = bench.orders(bench.owner, models::FETCH, input);
    bench.wait(second, "второй взялся", is_running);
    std::thread::sleep(Duration::from_millis(50));
    let state = bench.job(second).state;
    assert!(is_running(&state), "{state:?}");
    bench.models.let_go(HOLDER);
    bench.models.finish(HOLDER, Ok(()));
    assert!(matches!(bench.ended(second), JobState::Done { .. }));
}

/// Служба упала — её работа кончилась отказом, а следующую сделает тот же поток.
#[test]
fn a_crashed_service_ends_only_its_own_work() {
    let bench = Bench::with(|tools| {
        let usual = examine_by_name();
        tools.examine = Arc::new(move |path, stop| {
            assert!(!path.as_str().contains("cursed"), "так падает служба");
            usual(path, stop)
        });
    });
    let cursed = bench.orders(
        bench.owner,
        relink::RELINK,
        bench.relink("/found/cursed.wav"),
    );
    assert_eq!(why(&bench.ended(cursed)), reasons::CRASHED);
    let usual = bench.orders(
        bench.owner,
        relink::RELINK,
        bench.relink(fake::voice().to_str().unwrap()),
    );
    assert!(matches!(bench.ended(usual), JobState::Done { .. }));
}

/// Упала уже после расчёта: работа не висит вечно, а следующую делает тот же поток.
#[test]
fn a_service_that_stumbles_later_does_not_take_the_thread_with_it() {
    let bench = Bench::new();
    let stumbling = bench.orders(bench.owner, "sound.stumble", json!({}));
    let listening = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(listening, "следующей", is_running);
    let state = bench.ended(stumbling);
    assert!(matches!(state, JobState::Failed { .. }), "{state:?}");
}

/// В своей ветке программа балансирует и без права на сам проект. Проект остаётся каким был.
#[test]
fn a_program_balances_its_own_variant() {
    let bench = Bench::new();
    let guest = bench.guest("guest", &[Right::ReadProject, Right::EditOwnVariant]);
    let refused = bench.acts(guest, balance::BALANCE, podcast()).unwrap_err();
    assert_eq!(refused.missing_right, Some(Right::EditDirectly));
    let made = bench.acts(guest, "variant.make", json!({ "name": "Loud" }));
    let variant = made.unwrap()["id"].as_u64().unwrap();
    let before = bench.master();
    let input = json!({ "loudness": -16.0, "variant": variant });
    let job = bench.orders(guest, balance::BALANCE, input);
    let state = bench.ended(job);
    assert!(matches!(state, JobState::Done { .. }), "{state:?}");
    assert_eq!(bench.master(), before);
    let host = &bench.host;
    let own = host
        .frozen(host.project_turn(), VariantId(variant))
        .unwrap();
    assert_ne!(own.document.settings().audio().master().db(), before);
}

/// Вход стал другим — расчёт бросают сразу, а не досчитывают ненужное. Правка в стороне его не трогает.
#[test]
fn a_work_whose_input_has_changed_is_dropped_at_once() {
    let bench = Bench::new();
    let listening = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(listening, "начала", is_running);
    bench.person(EditorCommand::AddMarker { at: Time::ZERO });
    std::thread::sleep(Duration::from_millis(200));
    assert!(is_running(&bench.job(listening).state), "метка помешала");
    bench.turns_down();
    assert_eq!(bench.ended(listening), JobState::Outdated);
}

/// Отмена поднимает флаг расчёта, и кончается работа отменой, что бы служба ни вернула.
#[test]
fn a_cancelled_work_ends_as_cancelled() {
    let bench = Bench::new();
    let listening = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(listening, "начала", is_running);
    let session = bench.host.session();
    session.cancel_job(bench.owner, listening).unwrap();
    assert_eq!(bench.ended(listening), JobState::Cancelled);
}

/// Скачивание, чтение файла и звук стоят в разных очередях: гигабайт из сети не держит находку файла.
#[test]
fn kinds_of_work_do_not_wait_for_each_other() {
    let bench = Bench::new();
    let fetching = bench.orders(bench.owner, models::FETCH, json!({ "models": [HOLDER] }));
    bench.models.wait_for(HOLDER);
    let balancing = bench.orders(bench.owner, balance::BALANCE, podcast());
    assert!(matches!(bench.ended(balancing), JobState::Done { .. }));
    let relinking = bench.orders(
        bench.owner,
        relink::RELINK,
        bench.relink(fake::voice().to_str().unwrap()),
    );
    assert!(matches!(bench.ended(relinking), JobState::Done { .. }));
    assert!(!bench.job(fetching).state.is_over());
}

/// Сколько скачиваний идёт разом, решает настройка.
#[test]
fn the_settings_say_how_much_goes_at_once() {
    for at_once in [1, 3] {
        let limits = ClientSettings {
            downloads_at_once: at_once,
            ..ClientSettings::default()
        };
        let bench = Bench::within(limits, |_| ());
        let order = |model| bench.orders(bench.owner, models::FETCH, json!({ "models": [model] }));
        order(HOLDER);
        bench.models.wait_for(HOLDER);
        let second = order(EDGE);
        if at_once > 1 {
            bench.models.wait_for(EDGE);
            continue;
        }
        std::thread::sleep(Duration::from_millis(100));
        let state = bench.job(second).state;
        assert!(matches!(state, JobState::Queued { .. }), "{state:?}");
        bench.models.finish(HOLDER, Ok(()));
        bench.models.wait_for(EDGE);
    }
}

/// Права называет сама служба, и сверяют их при заказе: ждать расчёта ради отказа незачем.
#[test]
fn an_order_without_its_right_is_refused_at_once() {
    let bench = Bench::new();
    let watcher = bench.guest("watcher", &[Right::ReadProject, Right::ReadFiles]);
    let found = bench.relink(fake::voice().to_str().unwrap());
    let fetch = json!({ "models": [HOLDER] });
    for (action, input, right) in [
        (balance::BALANCE, podcast(), Right::EditDirectly),
        (relink::RELINK, found.clone(), Right::EditDirectly),
        (models::FETCH, fetch, Right::Network),
    ] {
        let refused = bench.acts(watcher, action, input).unwrap_err();
        assert_eq!(refused.missing_right, Some(right), "{action}");
    }
    let editor = bench.guest("editor", &[Right::ReadProject, Right::EditDirectly]);
    let refused = bench.acts(editor, relink::RELINK, found).unwrap_err();
    assert_eq!(refused.missing_right, Some(Right::ReadFiles));
}

/// Две программы просят одну и ту же сеть, у второй — вместе с другой. Качают её один раз, долю видят обе, и готово у обеих.
#[test]
fn two_orders_of_one_model_download_it_once() {
    let bench = Bench::new();
    let guest = bench.guest("guest", &[Right::ReadProject, Right::Network]);
    let first = bench.orders(bench.owner, models::FETCH, json!({ "models": [HOLDER] }));
    bench.models.wait_for(HOLDER);
    let second = bench.orders(guest, models::FETCH, json!({ "models": [HOLDER, EDGE] }));
    bench.wait(second, "второй заказ взят", is_running);
    bench.models.bring(HOLDER, 20_000_000);
    let has_share = |state: &JobState| matches!(state, JobState::Running { progress: Some(share) } if *share > 0.1);
    bench.wait(first, "доля", has_share);
    bench.models.finish(HOLDER, Ok(()));
    assert!(matches!(bench.ended(first), JobState::Done { .. }));
    bench.models.finish(EDGE, Ok(()));
    let JobState::Done { result } = bench.ended(second) else {
        panic!("второй заказ не дождался");
    };
    assert_eq!(result.unwrap()["models"], json!([HOLDER, EDGE]));
    assert_eq!(bench.models.started(), [HOLDER, EDGE]);
}

/// Первый передумал: второй не остаётся ни с чем, а продолжает с того же места.
#[test]
fn an_order_goes_on_when_the_one_it_waited_for_is_cancelled() {
    let bench = Bench::new();
    let input = json!({ "models": [HOLDER] });
    let first = bench.orders(bench.owner, models::FETCH, input.clone());
    bench.models.wait_for(HOLDER);
    let second = bench.orders(bench.owner, models::FETCH, input);
    let session = bench.host.session();
    session.cancel_job(bench.owner, first).unwrap();
    assert_eq!(bench.ended(first), JobState::Cancelled);
    bench.models.finish(HOLDER, Ok(()));
    assert!(matches!(bench.ended(second), JobState::Done { .. }));
    assert_eq!(bench.models.started(), [HOLDER, HOLDER]);
}

/// Каждая беда скачивания называется по-своему, а путей и слов системы заказчик не видит.
#[test]
fn a_failed_download_says_what_happened() {
    let bench = Bench::new();
    let network = StoreError::Network {
        file: "model".into(),
        reason: "timeout".into(),
    };
    let disk = StoreError::Disk {
        path: "/home/anna/models".into(),
        source: std::io::ErrorKind::PermissionDenied.into(),
    };
    let space = StoreError::NoSpace { needed: 7, free: 3 };
    for (error, expected) in [
        (network, reasons::MODEL_NETWORK),
        (StoreError::Damaged("model".into()), reasons::MODEL_DAMAGED),
        (space, reasons::MODEL_NO_SPACE),
        (StoreError::Busy, reasons::MODEL_BUSY),
        (disk, reasons::MODEL_NOT_STORED),
        (StoreError::Crashed, reasons::CRASHED),
    ] {
        let job = bench.orders(bench.owner, models::FETCH, json!({ "models": [HOLDER] }));
        bench.models.finish(HOLDER, Err(error));
        let state = bench.ended(job);
        assert_eq!(why(&state), expected);
        let JobState::Failed { refusal } = state else {
            unreachable!("причина уже названа");
        };
        assert_eq!(refusal.details["model"], HOLDER);
        assert!(!format!("{refusal:?}").contains("anna"));
        if expected == reasons::MODEL_NO_SPACE {
            assert_eq!(
                (&refusal.details["needed"], &refusal.details["free"]),
                (&json!(7), &json!(3))
            );
        }
    }
    for wrong in [
        json!({ "models": ["no-such-model"] }),
        json!({ "models": [] }),
    ] {
        let refused = bench.acts(bench.owner, models::FETCH, wrong).unwrap_err();
        assert_eq!(reason(&refused), reasons::MODEL_UNKNOWN);
    }
}

/// Скачанное есть сразу, а скачали, но на диске не оказалось — это не «готово».
#[test]
fn done_means_the_model_is_here() {
    let bench = Bench::new();
    bench.models.put(EDGE, Presence::Ready);
    let ready = bench.orders(bench.owner, models::FETCH, json!({ "models": [EDGE] }));
    assert!(matches!(bench.ended(ready), JobState::Done { .. }));
    assert!(bench.models.started().is_empty());
}

/// Рука ведёт ползунок: готовый баланс ждёт её, а звуковой поток тем временем делает следующее.
#[test]
fn a_result_waits_for_the_hand_and_the_row_does_not() {
    let bench = Bench::new();
    let session = bench.host.session();
    let guest = bench.guest("guest", &[Right::ReadProject, Right::EditDirectly]);
    let place = crate::model::project::Place::MAIN;
    session.begin_gesture(bench.owner, place).unwrap();
    let first = bench.orders(bench.owner, balance::BALANCE, podcast());
    let is_counted = |state: &JobState| matches!(state, JobState::Running { progress: Some(share) } if *share > 0.2);
    bench.wait(first, "первый считают", is_counted);
    // Посчитать то же второй раз можно, только если поток не стоит у чужой руки.
    let second = bench.orders(guest, balance::BALANCE, json!({ "loudness": -20.0 }));
    assert!(matches!(bench.ended(second), JobState::Done { .. }));
    assert!(!bench.job(first).state.is_over(), "рука ещё ведёт");
    let after = bench.master();
    session.cancel_gesture(bench.owner).unwrap();
    // Монтаж уже звучит иначе: первый итог к нему не относится.
    assert_eq!(bench.ended(first), JobState::Outdated);
    assert_eq!(bench.master(), after);
}

/// Рука отпустила: дождавшийся её баланс ложится. А файл встаёт и посреди жеста: он нашёлся сам по себе.
#[test]
fn a_waiting_result_lands_when_the_hand_lets_go() {
    let bench = Bench::new();
    let session = bench.host.session();
    let place = crate::model::project::Place::MAIN;
    session.begin_gesture(bench.owner, place).unwrap();
    let voice = fake::voice();
    let found = bench.relink(voice.to_str().unwrap());
    let relinking = bench.orders(bench.owner, relink::RELINK, found);
    assert!(matches!(bench.ended(relinking), JobState::Done { .. }));
    let balancing = bench.orders(bench.owner, balance::BALANCE, podcast());
    let before = bench.host.revision();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(bench.host.revision(), before, "под рукой не правят");
    session.cancel_gesture(bench.owner).unwrap();
    assert!(matches!(bench.ended(balancing), JobState::Done { .. }));
}

/// Метка в стороне расчёту не мешает, а громкость дорожки — уже другой вход: не применяется ничего.
#[test]
fn only_what_is_heard_makes_the_balance_outdated() {
    for is_heard in [false, true] {
        let gate = Gate::default();
        let bench = Bench::with(|tools| {
            let gate = Some(gate.clone());
            tools.workshop = Arc::new(NoCard { gate });
        });
        let before = bench.master();
        let job = bench.orders(bench.owner, balance::BALANCE, podcast());
        gate.wait_for_work();
        if is_heard {
            bench.turns_down();
        } else {
            bench.person(EditorCommand::AddMarker { at: Time::ZERO });
        }
        gate.open();
        let state = bench.ended(job);
        if is_heard {
            assert_eq!(state, JobState::Outdated);
            assert_eq!(bench.master(), before);
        } else {
            let JobState::Done { result } = state else {
                panic!("метка помешала: {state:?}");
            };
            let told = result.unwrap();
            let loudness = told[balance::LOUDNESS].as_f64().unwrap();
            assert!((loudness + 16.0).abs() < 0.3, "{loudness}");
            assert_eq!(told["revision"], bench.host.revision().0);
            assert_ne!(bench.master(), before);
            // Одна запись истории: одна отмена возвращает всё.
            bench.host.session().undo(bench.owner).unwrap();
            assert_eq!(bench.master(), before);
            assert_eq!(bench.document().markers().len(), 1);
        }
    }
}

/// Всё уже стоит как надо: работа кончается готовым, а в истории от неё ни следа.
#[test]
fn a_second_balance_has_nothing_to_change() {
    let bench = Bench::new();
    let first = bench.orders(bench.owner, balance::BALANCE, podcast());
    assert!(matches!(bench.ended(first), JobState::Done { .. }));
    let revision = bench.host.revision();
    let second = bench.orders(bench.owner, balance::BALANCE, podcast());
    let JobState::Done { result } = bench.ended(second) else {
        panic!("второй баланс не вышел");
    };
    assert_eq!(result.unwrap()["revision"], revision.0);
    assert_eq!(bench.host.revision(), revision);
}

/// Пока файл читали, источнику нашли другой: поздняя замена его не затирает.
#[test]
fn a_late_relink_does_not_replace_a_newer_one() {
    let gate = Gate::default();
    let bench = Bench::with(|tools| {
        let (usual, gate) = (examine_by_name(), gate.clone());
        tools.examine = Arc::new(move |path, stop| {
            if path.as_str().contains("slow") {
                gate.pass();
            }
            usual(path, stop)
        });
    });
    let job = bench.orders(bench.owner, relink::RELINK, bench.relink("/found/slow.wav"));
    gate.wait_for_work();
    bench.person(EditorCommand::RelinkMediaSource {
        media: bench.media,
        path: "/found/newer.wav".into(),
    });
    gate.open();
    assert_eq!(bench.ended(job), JobState::Outdated);
    let document = bench.document();
    let path = document.media_source(bench.media).unwrap().asset_path();
    assert_eq!(path, Some("/found/newer.wav"));
}

/// Другой проект: расчёт для прежнего кончается, а модель качается дальше — она годится любому.
#[test]
fn another_project_stops_what_was_about_the_former_one() {
    let gate = Gate::default();
    let bench = Bench::with(|tools| {
        let gate = Some(gate.clone());
        tools.workshop = Arc::new(NoCard { gate });
    });
    let balancing = bench.orders(bench.owner, balance::BALANCE, podcast());
    let fetching = bench.orders(bench.owner, models::FETCH, json!({ "models": [HOLDER] }));
    gate.wait_for_work();
    bench.models.wait_for(HOLDER);
    let (next, _, _) = spoken_film();
    let before = next.settings().audio().master();
    bench.host.open(Opened::new(next)).unwrap();
    gate.open();
    assert_eq!(bench.ended(balancing), JobState::Outdated);
    assert_eq!(bench.document().settings().audio().master(), before);
    bench.models.finish(HOLDER, Ok(()));
    assert!(matches!(bench.ended(fetching), JobState::Done { .. }));
}

/// Программа заканчивает: начатое бросают, ждущее в очереди не начинают, новое не берут.
#[test]
fn at_the_end_nothing_is_finished_and_nothing_new_is_taken() {
    let mut bench = Bench::new();
    let input = |model: &str| json!({ "models": [model] });
    let fetching = bench.orders(bench.owner, models::FETCH, input(HOLDER));
    bench.models.wait_for(HOLDER);
    let began = Instant::now();
    bench.engine.close();
    assert!(
        began.elapsed() < Duration::from_secs(2),
        "ждать было некого"
    );
    bench.models.wait_for_quiet();
    assert_eq!(bench.job(fetching).state, JobState::Cancelled);
    let refused = bench.acts(bench.owner, models::FETCH, input(EDGE));
    assert_eq!(reason(&refused.unwrap_err()), reasons::SESSION_CLOSING);
}

/// Заевшая служба выход не держит.
#[test]
fn a_stuck_service_does_not_hold_the_exit() {
    let gate = Gate::default();
    let mut bench = Bench::with(|tools| {
        let (usual, gate) = (examine_by_name(), gate.clone());
        tools.examine = Arc::new(move |path, stop| {
            gate.pass();
            usual(path, stop)
        });
    });
    let stuck = bench.orders(bench.owner, relink::RELINK, bench.relink("/found/slow.wav"));
    gate.wait_for_work();
    let began = Instant::now();
    bench.engine.close();
    assert!(began.elapsed() < PATIENCE / 4);
    assert_eq!(bench.job(stuck).state, JobState::Stopping);
    gate.open();
}

/// Программа без ряда служб — список коннекторов — заказов не берёт: делать их некому.
#[test]
fn without_a_row_an_order_is_refused_at_once() {
    let host = crate::session::open(
        spoken_film().0,
        &ClientSettings::default(),
        Default::default(),
    );
    let host = host.unwrap();
    let link = connect_window(&host.session()).unwrap().link;
    let request = Request::Act(Action {
        operation: OperationId::new("ask").unwrap(),
        seen: Some(host.session().view(link).unwrap().event),
        action: balance::BALANCE.to_owned(),
        input: podcast(),
    });
    let answer = host.session().handle(link, RequestId(1), request);
    let ServerMessage::Refused { refusal, .. } = answer else {
        panic!("ждали отказа: {answer:?}");
    };
    assert_eq!(reason(&refusal), reasons::ENGINE_NOT_HERE);
}

/// Монтаж без звука и громкость, какой не бывает, — отказы, а не правки.
#[test]
fn a_balance_of_nothing_is_an_honest_refusal() {
    let bench = Bench::new();
    let wrong = bench.acts(bench.owner, balance::BALANCE, json!({ "loudness": 3.0 }));
    let wrong = wrong.unwrap_err();
    assert_eq!(reason(&wrong), operations::reasons::VALUE_OUT_OF_RANGE);
    assert_eq!(wrong.field.as_deref(), Some("loudness"));
    let silent = TrackState::Muted(true);
    bench.person(EditorCommand::SetTrackState {
        track: bench.track,
        state: silent,
    });
    let before = bench.host.revision();
    let job = bench.orders(bench.owner, balance::BALANCE, podcast());
    assert_eq!(why(&bench.ended(job)), reasons::SOUND_SILENT);
    assert_eq!(bench.host.revision(), before);
}
