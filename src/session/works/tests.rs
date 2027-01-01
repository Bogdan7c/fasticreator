//! Ряд служб под настоящей сессией. Здесь стенд, а проверки лежат по смыслу рядом.
mod attaching;
mod cache_lab;
mod caches;
mod captions;
mod card;
mod completing;
mod copies;
mod downloads;
mod drafts_kept;
mod early;
mod edges;
mod effect_checks;
mod endings;
mod falls;
mod files;
mod footage;
mod formats;
mod frames;
mod hands;
mod hearing;
mod importing;
mod lasting;
mod masks;
mod matching;
mod meddling;
mod moved_footage;
mod objects;
mod orders;
mod own_drafts;
mod pages;
mod physics;
mod picking;
mod readings;
mod reads;
mod renewing;
mod replacing;
mod self_ordered;
mod series;
mod shelved;
mod silence;
mod sleepers;
mod sound;
mod speech;
mod stands;
mod steady;
mod switching;
mod track_again;
mod unfinished;
mod unseen;
mod voices;

use super::{
    fake::{Gate, NoCard, examine_by_name, spoken_film},
    service::Of,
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
        ClientSettings, EnginePorts, Keeper, ProgramPorts, connect_window,
        project::{Errands, ProjectActions},
        services::{balance, models, relink},
    },
    test_support::TempDir,
};
use document::editor::EditorCommand;
use kernel::{Arrival, DiskFiles, Link, NoEdits, Opened, Rights, Standing};
use model_store::{Presence, StoreError};
use protocol::{
    Action, ActsOn, ClientKind, ClientName, ConnectorId, Decision, Grant, Greeting, HistoryEffect,
    Job, JobId, JobState, OperationId, Priority, Request, RequestId, Right, Scope, ServerMessage,
};
use serde_json::json;
use stands::{
    Deaf, Doubling, Drawing, Filing, Helping, Lingering, Listening, Pondering, Stock, Stocking,
    Stumbling, Surveying, Teaching,
};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    time::{Duration, Instant},
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

const HOLDER: &str = "edgetam";

const EDGE: &str = "vitmatte-small-composition-1k";

/// Столько рука должна быть спокойна, прежде чем [`Drawing`] начнёт.
const CALM: Duration = Duration::from_millis(1);

fn all() -> Vec<Arc<dyn Service>> {
    let services = services::all().into_iter();
    services.map(|own| own.own).collect()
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
    /// Ворота, у которых стоят готовые файлы [`Filing`] и ответы [`Teaching`]: сначала перед сверкой, потом на самом переезде.
    ready: Gate,
    moves: Gate,
    /// Ворота, у которых [`Lingering`] смотрит на зависший диск.
    lingers: Gate,
    is_dead: Arc<AtomicBool>,
    /// Часы ядра: по ним замечают молчание.
    _keeper: Keeper,
    /// Сколько файлов сделала [`Filing`].
    written: Arc<AtomicUsize>,
    /// Процессы, которые завела [`Helping`].
    processes: Arc<Mutex<Vec<u32>>>,
    /// Чем занята [`Stocking`].
    stock: Arc<Stock>,
    /// Настройки, какими их видят службы.
    chosen: Arc<Mutex<Chosen>>,
    /// Ворота для того, кто прочтёт настройки следующим: см. [`holds_next_settings_read`](Bench::holds_next_settings_read).
    settings_read: Arc<Mutex<Option<Gate>>>,
    asked: std::cell::Cell<u32>,
}

/// Из чего собирают ряд: обычно все службы над монтажом с голосом, а проверка одной службы приносит свой монтаж.
struct Ground {
    limits: ClientSettings,
    /// Монтаж, а в нём файл голоса и его дорожка.
    film: (Project, MediaId, TrackId),
    /// Настоящие службы. Подставы встанут рядом сами.
    served: Vec<Arc<dyn Service>>,
    chosen: Chosen,
}

fn allowing(rights: &[Right]) -> Rights {
    let grants = rights.iter().map(|right| Grant {
        right: *right,
        decision: Decision::Allow,
        scope: anywhere(*right),
    });
    Rights::read(&DiskFiles, grants.collect())
}

/// Права на файлы всегда выдают на папку, поэтому проверкам им названа вся файловая система.
fn anywhere(right: Right) -> Scope {
    let mut scope = Scope::default();
    if kernel::names_a_place(right) {
        let root = std::path::absolute("/").unwrap();
        scope.folders = vec![root.display().to_string()];
    }
    scope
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
        Self::made_of(limits, None, change)
    }

    /// Рядом со всеми работает ещё одна служба.
    fn serving(service: Arc<dyn Service>, change: impl FnOnce(&mut Tools)) -> Self {
        Self::made_of(ClientSettings::default(), Some(service), change)
    }

    fn made_of(
        limits: ClientSettings,
        more: Option<Arc<dyn Service>>,
        change: impl FnOnce(&mut Tools),
    ) -> Self {
        let mut served = all();
        served.extend(more);
        let ground = Ground {
            limits,
            film: spoken_film(),
            served,
            chosen: fake::settings().now(),
        };
        Self::on(ground, change)
    }

    fn on(ground: Ground, change: impl FnOnce(&mut Tools)) -> Self {
        let Ground {
            limits,
            film: (project, media, track),
            served: mut services,
            chosen,
        } = ground;
        let desk = ExportDesk::alone(Box::new(FakeRunner::default()), limits.exports_kept());
        let models = FakeModels::default();
        let mut tools = fake::tools(Arc::new(NoCard::default()), &desk);
        tools.models = ModelShelf::new(Arc::new(models.clone()));
        change(&mut tools);
        let chosen = Arc::new(Mutex::new(chosen));
        let settings_read = Arc::<Mutex<Option<Gate>>>::default();
        let settings = {
            let (chosen, read) = (Arc::clone(&chosen), Arc::clone(&settings_read));
            Choices::of(move || {
                let told = chosen.lock().unwrap().clone();
                let gate = read.lock().unwrap().take();
                gate.into_iter().for_each(|gate| gate.pass());
                told
            })
        };
        let mut engine = EnginePorts::new(tools.clone(), settings.clone(), desk, &limits);
        services.push(Arc::new(Of(Listening)));
        services.push(Arc::new(Of(Doubling)));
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
        let is_dead = Arc::<AtomicBool>::default();
        let (ready, moves, lingers) = (Gate::default(), Gate::default(), Gate::default());
        let written = Arc::<AtomicUsize>::default();
        services.push(Arc::new(Of(Filing {
            ready: ready.clone(),
            moves: moves.clone(),
            written: Arc::clone(&written),
        })));
        let processes = Arc::<Mutex<Vec<u32>>>::default();
        services.push(Arc::new(Of(Helping {
            processes: Arc::clone(&processes),
        })));
        let stock = Arc::<Stock>::default();
        services.push(Arc::new(Of(Stocking(Arc::clone(&stock)))));
        services.push(Arc::new(Of(Surveying)));
        services.push(Arc::new(Of(Teaching {
            gate: ready.clone(),
        })));
        services.push(Arc::new(Of(Lingering {
            gate: lingers.clone(),
            is_dead: Arc::clone(&is_dead),
        })));
        engine.works = Works::of(services, tools, settings, limits.staff());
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
        engine.start_works(&host).unwrap();
        let keeper = Keeper::of_dues(host.clone()).unwrap();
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
            ready,
            moves,
            lingers,
            is_dead,
            _keeper: keeper,
            written,
            processes,
            stock,
            chosen,
            settings_read,
            asked: Default::default(),
        }
    }

    /// Следующий, кто прочтёт настройки, встанет у ворот с прочитанным в руках. Так поток служб задерживают посреди круга.
    fn holds_next_settings_read(&self) -> Gate {
        let gate = Gate::default();
        *self.settings_read.lock().unwrap() = Some(gate.clone());
        self.engine.attention().stir();
        gate.wait_for_work();
        gate
    }

    /// Ряд, который ждёт зависших одну секунду и заменяет разом не больше стольких.
    fn impatient(replaced: u32) -> Self {
        Self::impatient_with(replaced, |_| ())
    }

    fn impatient_with(replaced: u32, change: impl FnOnce(&mut Tools)) -> Self {
        let limits = ClientSettings {
            stuck_seconds: 1,
            stuck_replaced: replaced,
            ..ClientSettings::default()
        };
        Self::within(limits, change)
    }

    /// Просит, пока не откажут. Место освобождают чуть позже, чем кончается работа зависшего.
    fn refused_at_last(&self, action: &str, input: &Value) -> Refusal {
        let deadline = Instant::now() + PATIENCE;
        loop {
            match self.acts(self.owner, action, input.clone()) {
                Err(refusal) => return refusal,
                Ok(told) => {
                    let job = JobId(told["job"].as_u64().unwrap());
                    let _ = self.host.session().cancel_job(self.owner, job);
                    assert!(Instant::now() < deadline, "отказа так и нет");
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Просит, пока не возьмут.
    fn taken_at_last(&self, action: &str, input: &Value) -> JobId {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Ok(told) = self.acts(self.owner, action, input.clone()) {
                return JobId(told["job"].as_u64().unwrap());
            }
            assert!(Instant::now() < deadline, "руки так и не вернулись");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Ждёт, пока поток, который делал такую работу, освободится: он убирает за собой чуть позже, чем кончается работа.
    fn quiet(&self, action: &str) {
        let deadline = Instant::now() + PATIENCE;
        let action = self.engine.works.port.service(action).unwrap();
        while self.engine.works.is_busy(action.occupation()) {
            assert!(Instant::now() < deadline, "поток так и занят");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Оба итога отложены, пока человек расстаётся с проектом. Он остался, а диск умер, и понесённый снова завис. Ответ — кто завис и кто стоит за ним: отложенное
    /// носят по кругу, и первым мог оказаться любой.
    fn hangs_handing_in(&self, [one, two]: [JobId; 2]) -> [JobId; 2] {
        self.is_dead.store(true, Ordering::SeqCst);
        // Их ещё могли нести с прошлого звонка: разреши править сейчас — и такой итог успел бы лечь. Сначала дожидаются, что завис первый же, кого понесли потом.
        self.host.refuse_edits(NoEdits::Ending);
        self.host.accept_edits(NoEdits::Ending);
        self.lingers.wait_for_work();
        self.host.accept_edits(NoEdits::Parting);
        let row = self.engine.works.row.as_ref().unwrap();
        if row.crew().handed_in() == Some(one) {
            [one, two]
        } else {
            [two, one]
        }
    }

    /// Ждёт, пока тот, кто несёт отложенное, кончит свой заход. Заход, начатый раньше перемены на диске, мог посмотреть на файл ещё
    /// до неё, а лечь уже после.
    fn nothing_is_being_handed_in(&self) {
        let deadline = Instant::now() + PATIENCE;
        let row = self.engine.works.row.as_ref().unwrap();
        while row.crew().handed_in().is_some() {
            assert!(Instant::now() < deadline, "отложенное всё несут");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn guest(&self, name: &str, rights: &[Right]) -> Link {
        self.guest_with(name, allowing(rights))
    }

    /// То же, но файлы ему открыты только в этой папке.
    fn guest_in(&self, name: &str, rights: &[Right], folder: &Path) -> Link {
        let grants = rights.iter().map(|right| {
            let mut scope = anywhere(*right);
            if !scope.folders.is_empty() {
                scope.folders = vec![folder.display().to_string()];
            }
            Grant {
                right: *right,
                decision: Decision::Allow,
                scope,
            }
        });
        self.guest_with(name, Rights::read(&DiskFiles, grants.collect()))
    }

    fn guest_with(&self, name: &str, rights: Rights) -> Link {
        let connector = ConnectorId::new(name).unwrap();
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

    /// Права коннектора с этого мига: ровно эти.
    fn gives(&self, name: &str, rights: &[Right]) {
        let connector = ConnectorId::new(name).unwrap();
        self.host.set_rights(&connector, allowing(rights));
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

    /// Просьба, которую приняли, а составить ещё не успели: окно просит именно так, и составляют их в своих потоках.
    fn accepts(&self, action: &str, input: Value) -> kernel::Placing {
        self.asked.set(self.asked.get() + 1);
        let session = self.host.session();
        let action = Action {
            operation: OperationId::new(format!("ask-{}", self.asked.get())).unwrap(),
            seen: Some(session.view(self.owner).unwrap().event),
            action: action.to_owned(),
            input,
        };
        let accepted = session.begin_order(self.owner, action, Default::default());
        accepted.unwrap()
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

    fn undoes(&self) {
        self.undoes_of(self.owner);
    }

    /// То же о последней правке клиента: чужую отмена не трогает.
    fn undoes_of(&self, client: Link) {
        let revision = self.host.revision();
        let undo = Request::Undo {
            operation: OperationId::new(format!("undo-{}", revision.0)).unwrap(),
            variant: VariantId::MAIN,
            expected: revision,
        };
        let answer = self.host.session().handle(client, RequestId(0), undo);
        assert!(
            !matches!(answer, ServerMessage::Refused { .. }),
            "{answer:?}"
        );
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

/// Диск, на котором чтение этих файлов виснет, пока не отпустят. Веления остановиться зависший не слышит, как и настоящий.
#[derive(Clone, Default)]
struct DeadDisk(Arc<std::collections::BTreeMap<&'static str, Gate>>);

impl DeadDisk {
    fn with(files: &[&'static str]) -> Self {
        let files = files.iter().map(|file| (*file, Gate::default()));
        Self(Arc::new(files.collect()))
    }

    /// Чем теперь читают файлы.
    fn examine(&self) -> Examine {
        let (disk, usual) = (self.clone(), examine_by_name());
        Arc::new(move |path, stop| {
            let mut dead = disk.0.iter();
            let dead = dead.find(|(file, _)| path.as_str().ends_with(**file));
            if let Some((_, gate)) = dead {
                gate.pass();
            }
            usual(path, stop)
        })
    }

    /// Чтение этого файла зависло.
    fn wait_for_reader(&self, file: &str) {
        self.0[file].wait_for_work();
    }

    /// Диск ожил: чтение кончается.
    fn wakes(&self, file: &str) {
        self.0[file].open();
    }
}
