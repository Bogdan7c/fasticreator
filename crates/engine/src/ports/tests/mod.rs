//! Порты движка глазами клиента ядра: настоящая сессия, настоящая видеокарта, окна нет.
mod branches;
mod captures;
mod diagnostics;
mod exports;
mod findings;
mod frames;
mod hearing;
mod measures;
mod orders;
mod planning;
mod prices;
mod reports;
mod shapes;
mod shots;
mod sounds;
mod waiting;

use super::*;
use crate::{
    cache_care::CacheCare,
    export::{ExportDesk, fake::FakeRunner},
    model::{
        clip_style::ClipStyle,
        knowledge::Knowledge,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed, TrackKind},
        shape::{Shape, ShapeKind},
        time::{Time, TimeRange},
    },
    ports::{
        diagnostics::{Diagnostics, TellingLimits},
        exports::{ExportActions, ExportWorker, OwnerReads},
    },
    test_support::{DirectEdits, TempDir},
};
use document::{
    editor::{DocumentOrigin, HistoryLimits},
    model::identity::{IdentitySource, ProjectId},
    project_file::Variants,
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{
    num::{NonZeroU64, NonZeroUsize},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
struct Counted(AtomicU64);

impl IdentitySource for Counted {
    fn fresh(&self) -> ProjectId {
        ProjectId::from_random(u128::from(self.0.fetch_add(1, Ordering::Relaxed) + 1))
    }
}

/// Видеокарта проверок и пустые полки. Карту можно «потерять».
struct TestShop {
    kit: Option<Kit>,
}

impl Workshop for TestShop {
    fn kit(&self) -> Result<Kit, Refusal> {
        self.kit
            .clone()
            .ok_or_else(|| Refusal::new(RefusalCode::Unavailable).because(reasons::CARD_NOT_OPENED))
    }

    fn shelves(&self) -> Result<crate::shelves::Shelves, Refusal> {
        Ok(self.kit()?.shelves)
    }

    fn ready(&self) -> Result<(), Refusal> {
        self.kit().map(drop)
    }

    /// Как у службы без окна: свою карту она открывает только по просьбе, и заранее о ней ничего не известно.
    fn ready_for_file(&self) -> Result<(), Refusal> {
        Ok(())
    }
}

/// Чтения о программе и о картинке со звуком: порт у ядра один.
struct AllOwn(Vec<Arc<dyn Readings>>);

impl AllOwn {
    fn owner_of(&self, query: &str) -> &dyn Readings {
        let mut owners = self.0.iter();
        let own = owners.find(|own| own.list().iter().any(|own| own.id == query));
        &**own.unwrap_or(&self.0[0])
    }
}

impl Readings for AllOwn {
    fn list(&self) -> Vec<Capability> {
        self.0.iter().flat_map(|own| own.list()).collect()
    }

    fn ready(&self, query: &str) -> Result<(), Refusal> {
        self.owner_of(query).ready(query)
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        self.owner_of(asked.query).read(asked)
    }
}

/// Действия двух хозяев одним портом: в программе их складывает сессия.
struct Both(Arc<ExportActions>, Arc<Diagnostics>);

impl Both {
    fn owner(&self, action: &str) -> &dyn Actions {
        let is_second = Actions::list(&*self.1).iter().any(|own| own.id == action);
        if is_second { &*self.1 } else { &*self.0 }
    }
}

impl Actions for Both {
    fn list(&self) -> Vec<Capability> {
        let (first, second) = (Actions::list(&*self.0), Actions::list(&*self.1));
        first.into_iter().chain(second).collect()
    }

    fn ready(&self, action: &str) -> Result<(), Refusal> {
        self.owner(action).ready(action)
    }

    fn variant_of(&self, action: &str, input: &Value) -> Option<VariantId> {
        self.owner(action).variant_of(action, input)
    }

    fn is_about_project(&self, action: &str, input: &Value) -> bool {
        self.owner(action).is_about_project(action, input)
    }

    fn access(&self, action: &str, input: &Value) -> Result<Vec<operations::Access>, Refusal> {
        self.owner(action).access(action, input)
    }

    fn names_files_later(&self, action: &str) -> bool {
        self.owner(action).names_files_later(action)
    }

    fn access_for(
        &self,
        client: protocol::ClientId,
        action: &str,
        input: &Value,
    ) -> Result<Vec<operations::Access>, Refusal> {
        self.owner(action).access_for(client, action, input)
    }

    fn perform(
        &self,
        asked: &kernel::Asked,
        action: &str,
        input: &Value,
    ) -> Result<Acted, Refusal> {
        self.owner(action).perform(asked, action, input)
    }
}

impl Readings for Both {
    fn list(&self) -> Vec<Capability> {
        let (first, second) = (Readings::list(&*self.0), Readings::list(&*self.1));
        first.into_iter().chain(second).collect()
    }

    fn ready(&self, query: &str) -> Result<(), Refusal> {
        let is_first = Readings::list(&*self.0).iter().any(|own| own.id == query);
        if is_first {
            return Ok(());
        }
        Readings::ready(&*self.1, query)
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let is_first = Readings::list(&*self.0)
            .iter()
            .any(|own| own.id == asked.query);
        let owner: &dyn Readings = if is_first { &*self.0 } else { &*self.1 };
        owner.read(asked)
    }
}

/// Стол: проект, ядро, движок и клиенты, которые говорят только языком сообщений.
struct Bench {
    host: Host,
    resources: Arc<MediaResources>,
    exports: Arc<ExportActions>,
    diagnostics: Arc<Diagnostics>,
    desk: ExportDesk,
    runner: FakeRunner,
    /// Кеш, из которого экспорт берёт готовое.
    cache: CacheCare,
    /// Живёт, пока жив стол: переносит экспорты в очередь.
    worker: Option<ExportWorker>,
    folder: TempDir,
}

fn serving() -> ServingLimits {
    ServingLimits {
        picture_side: NonZeroU32::new(320).unwrap(),
        sound: Duration::from_secs(5),
        rest_after: Duration::from_secs(30),
        waiting: NonZeroUsize::new(16).unwrap(),
    }
}

fn telling() -> TellingLimits {
    TellingLimits {
        rows: NonZeroUsize::new(100).unwrap(),
        most_rows: NonZeroUsize::new(1_000).unwrap(),
        seconds: NonZeroU32::new(10).unwrap(),
    }
}

/// Видеокарта проверок и пустые полки в этой папке.
fn kit_in(folder: &TempDir) -> Kit {
    Kit::of_tests(folder.path())
}

impl Bench {
    fn new(project: Project) -> Self {
        let folder = TempDir::new("ports");
        let kit = kit_in(&folder);
        Self::with(project, Some(kit), folder, settings())
    }

    /// Стол с картой, где одному клиенту отведено столько памяти, а сторона картинки не ограничена.
    fn measured(project: Project, bytes: u64) -> Self {
        let folder = TempDir::new("ports");
        let kit = kit_in(&folder);
        let mut settings = settings();
        settings.hub.leases.bytes_per_client = bytes;
        let limits = ServingLimits {
            picture_side: NonZeroU32::new(1_920).unwrap(),
            ..serving()
        };
        Self::over(project, Some(kit), folder, (settings, limits))
    }

    /// Стол, где на всё, что отдано одному клиенту, отведено столько памяти, а карты нет: до неё дело дойти не должно.
    fn tight(project: Project, bytes: u64) -> Self {
        let mut settings = settings();
        settings.hub.leases.bytes_per_client = bytes;
        Self::with(project, None, TempDir::new("ports"), settings)
    }

    /// Стол, на котором видеокарты нет.
    fn without_card(project: Project) -> Self {
        Self::with(project, None, TempDir::new("ports"), settings())
    }

    fn with(project: Project, kit: Option<Kit>, folder: TempDir, settings: Settings) -> Self {
        Self::over(project, kit, folder, (settings, serving()))
    }

    fn over(
        project: Project,
        kit: Option<Kit>,
        folder: TempDir,
        (settings, limits): (Settings, ServingLimits),
    ) -> Self {
        let shop: Arc<dyn Workshop> = Arc::new(TestShop { kit });
        let runner = FakeRunner::default();
        let cache = CacheCare::of(folder.path().join("cache"));
        let desk = ExportDesk::new(Box::new(runner.clone()), 100, cache.gates().clone());
        let resources = Arc::new(MediaResources::new(Arc::clone(&shop), limits));
        let exports = Arc::new(ExportActions::new(Arc::clone(&shop), desk.clone()));
        let diagnostics = Arc::new(Diagnostics::new(shop, telling()));
        let both = Arc::new(Both(exports.clone(), diagnostics.clone()));
        let ports = Ports {
            clock: Arc::new(SystemClock::started_now()),
            files: Arc::new(DiskFiles),
            identities: Arc::new(Counted::default()),
            actions: both.clone(),
            resources: resources.clone(),
            readings: Arc::new(AllOwn(vec![
                diagnostics.clone(),
                resources.clone(),
                exports.clone(),
                Arc::new(Findings::default()),
            ])),
        };
        let opened = Opened {
            document: project,
            origin: DocumentOrigin::New,
            variants: Variants::NONE,
            untied: Vec::new(),
        };
        let name = SessionId::new("run-1").unwrap();
        let host = Host::open_session(name, opened, settings, ports).unwrap();
        exports.serve(&host);
        resources.serve(&host);
        let worker = exports.carry(&host, OwnerReads::TheList, PATIENCE).unwrap();
        Self {
            host,
            resources,
            exports,
            diagnostics,
            desk,
            runner,
            cache,
            worker: Some(worker),
            folder,
        }
    }

    /// Подтверждённое в главной ветке.
    fn document(&self) -> Project {
        self.host
            .frozen(self.host.project_turn(), VariantId::MAIN)
            .unwrap()
            .document
    }

    /// Человек за окном: ему открыто всё.
    fn owner(&self) -> Program {
        self.connect("window", (Standing::Owner, ClientKind::Window), Vec::new())
    }

    /// Чужая программа с этими правами. Видеопамять ей не отдать: берёт байтами.
    fn program(&self, name: &str, rights: &[Right]) -> Program {
        self.come(name, rights, vec![Delivery::Raw])
    }

    /// Клиент внутри программы: ему видеопамять отдают как есть.
    fn insider(&self, name: &str, rights: &[Right]) -> Program {
        self.come(name, rights, vec![Delivery::Shared, Delivery::Raw])
    }

    /// Чужая программа, которой права на проект дали в одной ветке.
    fn program_in(&self, name: &str, rights: &[Right], variant: VariantId) -> Program {
        self.arrive(name, rights, (vec![Delivery::Raw], vec![variant]))
    }

    fn come(&self, name: &str, rights: &[Right], deliveries: Vec<Delivery>) -> Program {
        self.arrive(name, rights, (deliveries, Vec::new()))
    }

    fn arrive(
        &self,
        name: &str,
        rights: &[Right],
        (deliveries, variants): (Vec<Delivery>, Vec<VariantId>),
    ) -> Program {
        let connector = ConnectorId::new(name).unwrap();
        let grants = rights.iter().map(|right| Grant {
            right: *right,
            decision: Decision::Allow,
            scope: Scope {
                folders: (*right == Right::WriteFiles)
                    .then(|| self.folder.path().to_str().unwrap().to_owned())
                    .into_iter()
                    .collect(),
                // Файлы ни в какой ветке не лежат.
                variants: match right {
                    Right::WriteFiles => Vec::new(),
                    _ => variants.clone(),
                },
                ..Scope::default()
            },
        });
        let grants = self.host.signed(grants.collect());
        let rights = Rights::read(&DiskFiles, grants);
        self.host.load_rights(&connector, rights).unwrap();
        let guest = (Standing::Guest(connector), ClientKind::Program);
        self.connect(name, guest, deliveries)
    }

    fn connect(
        &self,
        name: &str,
        (standing, kind): (Standing, ClientKind),
        deliveries: Vec<Delivery>,
    ) -> Program {
        let session = self.host.session();
        let joined = session.connect(Arrival {
            greeting: Greeting {
                version: VERSION,
                name: ClientName::new(name).unwrap(),
                resume: None,
                deliveries: deliveries.clone(),
            },
            standing,
            kind,
            deliveries,
        });
        let link = joined.unwrap().link;
        Program { session, link }
    }
}

struct Program {
    session: Session,
    link: Link,
}

impl Program {
    /// Просьба и ответ проходят дорогу через текст, как у настоящей чужой программы.
    fn ask(&self, request: Request) -> ServerMessage {
        let text = serde_json::to_string(&request).unwrap();
        let request = serde_json::from_str(&text).unwrap();
        let answer = self.session.handle(self.link, RequestId(7), request);
        let text = serde_json::to_string(&answer).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn lease(&self, resource: &str, input: Value) -> Result<Lease, Refusal> {
        self.lease_at(resource, input, Place::root(VariantId(1)))
    }

    fn lease_at(&self, resource: &str, input: Value, place: Place) -> Result<Lease, Refusal> {
        let request = Request::Acquire {
            resource: resource.to_owned(),
            input,
            place,
        };
        match self.ask(request) {
            ServerMessage::Lease { lease, .. } => Ok(lease),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали аренды: {other:?}"),
        }
    }

    /// Все байты аренды, кусок за куском.
    fn bytes(&self, lease: &Lease) -> Vec<u8> {
        let mut whole = Vec::new();
        loop {
            let request = Request::Fetch {
                resource: lease.id,
                offset: whole.len() as u64,
            };
            let ServerMessage::Piece { total, bytes, .. } = self.ask(request) else {
                panic!("ждали куска");
            };
            whole.extend_from_slice(&bytes);
            if whole.len() as u64 == total {
                return whole;
            }
        }
    }

    fn read(&self, query: &str, input: Value, page: Option<Page>) -> Result<PageOf, Refusal> {
        let request = Request::Read(Read {
            query: query.to_owned(),
            input,
            place: Place::root(VariantId(1)),
            state: DocumentState::Confirmed,
            at: None,
            page,
        });
        match self.ask(request) {
            ServerMessage::Page { page, .. } => {
                self.check_shape(query, &page.items);
                Ok(page)
            }
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали страницы: {other:?}"),
        }
    }

    /// Ответ обязан быть таким, каким его обещает описание возможности.
    fn check_shape(&self, name: &str, told: &Value) {
        let (all, _) = self.session.capabilities();
        let known = all.iter().find(|one| one.id == name);
        let known = known.unwrap_or_else(|| panic!("ответили на неописанное: {name}"));
        shapes::assert_told_as_described(&known.output, told, name);
    }

    fn act(&self, key: &str, action: &str, input: Value) -> Result<Value, Refusal> {
        self.act_after(EventNumber(0), key, action, input)
    }

    /// То же, когда программа уже знает, что стало с проектом.
    fn act_now(&self, key: &str, action: &str, input: Value) -> Result<Value, Refusal> {
        self.act_after(self.situation().event, key, action, input)
    }

    fn act_after(
        &self,
        seen: EventNumber,
        key: &str,
        action: &str,
        input: Value,
    ) -> Result<Value, Refusal> {
        let request = Request::Act(Action {
            operation: OperationId::new(key).unwrap(),
            seen: Some(seen),
            action: action.to_owned(),
            input,
        });
        match self.ask(request) {
            ServerMessage::Done { output, .. } => {
                self.check_shape(action, &output);
                Ok(output)
            }
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали ответа: {other:?}"),
        }
    }

    fn edit(&self, key: &str, command: &str, input: Value) -> Receipt {
        let edit = json!({
            "operation": key,
            "place": { "variant": 1 },
            "expected": self.situation().revision,
            "commands": [{ "op": command, "input": input }],
        });
        match self.ask(Request::Edit(serde_json::from_value(edit).unwrap())) {
            ServerMessage::Receipt { receipt, .. } => receipt,
            other => panic!("ждали квитанции: {other:?}"),
        }
    }

    fn situation(&self) -> Situation {
        match self.ask(Request::Situation) {
            ServerMessage::Situation { situation, .. } => *situation,
            other => panic!("ждали положения дел: {other:?}"),
        }
    }

    /// Ждёт, пока работа станет такой.
    fn wait_for_job(&self, job: u64, is_it: impl Fn(&JobState) -> bool) -> Job {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let jobs = self.situation().jobs;
            let own = jobs.into_iter().find(|own| own.id == JobId(job)).unwrap();
            if is_it(&own.state) {
                return own;
            }
            assert!(Instant::now() < deadline, "не дождались: {:?}", own.state);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn reason(refusal: &Refusal) -> &str {
    refusal.reason.as_deref().unwrap_or_default()
}

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Проект из одного файла, который лежит с самого начала.
fn film_of(path: &Path, streams: MediaStreams, length: f64) -> Project {
    let mut project = Project::new(Default::default());
    let spec =
        MediaSourceSpec::new("file", streams, seconds(length)).with_path(path.to_str().unwrap());
    let source = project.add_source(spec).unwrap();
    let clip = ClipSpec::media_stream(
        "file",
        source,
        streams.primary(),
        TimeRange::new(Time::ZERO, seconds(length)).unwrap(),
        Time::ZERO,
        Speed::NORMAL,
    );
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    project.insert_media(clip, place).unwrap();
    project
}

/// Прибавляет клип файла, которого нет на месте.
fn with_a_lost_file(mut project: Project, stream: MediaKind) -> Project {
    let streams = MediaStreams::only(stream);
    let lost = MediaSourceSpec::new("lost", streams, seconds(2.0)).with_path("/nonexistent/lost");
    let lost = project.add_source(lost).unwrap();
    let range = TimeRange::new(Time::ZERO, seconds(2.0)).unwrap();
    let clip = ClipSpec::media("lost", lost, range, Time::ZERO, Speed::NORMAL);
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    project
        .insert_media(clip.with_stream(stream), place)
        .unwrap();
    project
}

/// Сколько видно прямоугольника в каждой трети [`drawn_film`], в процентах.
const SHARES: [f32; 3] = [100.0, 50.0, 20.0];

/// Шесть секунд без единого файла: белый прямоугольник, который каждые две секунды становится бледнее. Рисует его любая
/// видеокарта.
fn drawn_film() -> Project {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    for (number, share) in SHARES.into_iter().enumerate() {
        let start = number as f64 * 2.0;
        let range = TimeRange::new(seconds(start), seconds(start + 2.0)).unwrap();
        let spec = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
        let clip = project.add_clip(track, spec).unwrap();
        let mut style = ClipStyle::default();
        style.opacity = share;
        project
            .set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
    }
    project
}

/// Шесть секунд видеофайла, где яркость каждого кадра своя.
fn counting_film() -> Project {
    let video = MediaStreams::only(MediaKind::Video);
    film_of(&media_engine::test_support::counter(), video, 6.0)
}

/// Сессия, которой хватает подтверждённого проекта: ни карты, ни клиентов.
pub(crate) fn host_of(opened: Opened) -> Host {
    host_by(Arc::new(SystemClock::started_now()), opened)
}

/// То же, но время сессии говорят эти часы.
pub(crate) fn host_by(clock: Arc<dyn Clock>, opened: Opened) -> Host {
    let ports = Ports {
        clock,
        files: Arc::new(DiskFiles),
        identities: Arc::new(Counted::default()),
        actions: Arc::new(NothingHere),
        resources: Arc::new(NothingHere),
        readings: Arc::new(NothingHere),
    };
    let name = SessionId::new("run-1").unwrap();
    Host::open_session(name, opened, settings(), ports).unwrap()
}

fn settings() -> Settings {
    let many = NonZeroUsize::new(10_000).unwrap();
    Settings {
        hub: HubLimits {
            clients: ClientLimits {
                guests: 8,
                remembered: 4,
                remembered_for: PATIENCE,
                gestures: 4,
                refusals: 16,
                same_refusal_after: Duration::ZERO,
            },
            events: EventLimits {
                waiting: many,
                kept: many.get(),
            },
            questions: QuestionLimits {
                waiting: 4,
                answer_within: PATIENCE,
                answer_kept: PATIENCE,
            },
            operations: OperationLimits {
                answers: 1_000,
                kept_for: PATIENCE,
                forgotten: 1_000,
            },
            jobs: QueueLimits {
                waiting_per_connector: 8,
                waiting_from_kernel: 8,
                finished_kept: 16,
                jobs_in_series: 64,
                background_turn: NonZeroU32::new(4).unwrap(),
                progress_every: Duration::ZERO,
            },
            leases: LeaseLimits {
                per_client: 4,
                bytes_per_client: 64 << 20,
                bytes_in_all: u64::MAX,
                longest: PATIENCE,
            },
        },
        session: SessionLimits {
            attempts: NonZeroU32::new(4).unwrap(),
            conflicts_told: 4,
            objects_told: 4,
            awaited_per_client: 4,
            chores_at_once: 8,
            commands_in_edit: 100,
            variants: 8,
            largest_message_bytes: 1 << 24,
            largest_piece_bytes: NonZeroU64::new(1 << 16).unwrap(),
            requests_at_once: 8,
        },
        history: HistoryLimits::default(),
        events_from: EventNumber(0),
        revisions_from: Revision(0),
        handles_from: 0,
    }
}
