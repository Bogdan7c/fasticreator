//! Стол для проверок двери: настоящая сессия ядра, её сторож, владелец и дверь с открытыми каналами.
//!
//! Порты берутся любые свободные, папки — временные: рядом идут другие проверки.
#![allow(dead_code)]
// Каждая проверка собирается отдельно и берёт отсюда своё.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

pub mod caller;

use channel::{
    Door, DoorLimits, LocalDoor, LocalPlace, Loopback, Origin, Pass, SecretPrint, WebDoor, WebPlace,
};
use document::{
    editor::{EditorCommand, HistoryLimits},
    model::{
        fixtures::{Fixture, FixtureId},
        identity::{IdentitySource, ProjectId},
        project::{Place, Project},
        time::Time,
    },
};
use kernel::*;
use protocol::*;
use std::{
    num::{NonZeroU32, NonZeroU64, NonZeroUsize},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
pub const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
struct Counted(AtomicU64);

impl IdentitySource for Counted {
    fn fresh(&self) -> ProjectId {
        ProjectId::from_random(u128::from(self.0.fetch_add(1, Ordering::Relaxed) + 1))
    }
}

pub struct Bench {
    pub host: Host,
    pub session: Session,
    pub window: Link,
    pub door: Door,
    passes: Vec<Pass>,
    folder: PathBuf,
    is_over: Arc<AtomicBool>,
    keeper: Option<JoinHandle<()>>,
}

/// Пределы двери, при которых ни одна честная проверка в них не упрётся.
pub fn door_limits() -> DoorLimits {
    DoorLimits {
        largest_message_bytes: 1 << 20,
        requests_at_once: 8,
        connections: 32,
        strangers: 16,
        greet_within: PATIENCE,
        stalled_after: PATIENCE,
        silence: PATIENCE,
    }
}

pub fn hub_limits() -> HubLimits {
    HubLimits {
        clients: ClientLimits {
            guests: 32,
            remembered: 8,
            remembered_for: PATIENCE,
            gestures: 4,
            refusals: 32,
            same_refusal_after: Duration::ZERO,
        },
        events: EventLimits {
            waiting: NonZeroUsize::new(10_000).unwrap(),
            kept: 10_000,
        },
        questions: QuestionLimits {
            waiting: 8,
            answer_within: PATIENCE,
            answer_kept: PATIENCE,
        },
        operations: OperationLimits {
            answers: 10_000,
            kept_for: PATIENCE,
            forgotten: 10_000,
        },
        jobs: QueueLimits {
            waiting_per_connector: 16,
            waiting_from_kernel: 16,
            finished_kept: 64,
            jobs_in_series: 512,
            background_turn: NonZeroU32::new(4).unwrap(),
            progress_every: Duration::ZERO,
        },
        leases: LeaseLimits {
            per_client: 8,
            bytes_per_client: 1 << 20,
            bytes_in_all: u64::MAX,
            longest: PATIENCE,
        },
    }
}

/// Чем стол отличается от обычного.
pub struct Setting {
    pub hub: HubLimits,
    pub door: DoorLimits,
    pub actions: Arc<dyn Actions>,
    pub resources: Arc<dyn Resources>,
    pub readings: Arc<dyn Readings>,
    /// С какого номера считать события. Программа начинает со случайного, и ноль — «ничего не видела» — у неё всегда чужой.
    pub events_from: EventNumber,
}

impl Default for Setting {
    fn default() -> Self {
        Self {
            hub: hub_limits(),
            door: door_limits(),
            actions: Arc::new(NothingHere),
            resources: Arc::new(NothingHere),
            readings: Arc::new(NothingHere),
            events_from: EventNumber(0),
        }
    }
}

impl Bench {
    pub fn new() -> Self {
        Self::with(Setting::default())
    }

    pub fn with(setting: Setting) -> Self {
        static BENCHES: AtomicU64 = AtomicU64::new(0);
        let number = BENCHES.fetch_add(1, Ordering::Relaxed);
        let name = format!("run-{}-{number}", std::process::id());
        let session = SessionLimits {
            attempts: NonZeroU32::new(64).unwrap(),
            conflicts_told: 8,
            objects_told: 4,
            awaited_per_client: 8,
            chores_at_once: 8,
            commands_in_edit: 10_000,
            variants: 16,
            largest_message_bytes: setting.door.largest_message_bytes as u64,
            largest_piece_bytes: NonZeroU64::new(1 << 16).unwrap(),
            requests_at_once: 8,
        };
        let opened = Opened::new(Fixture::load(FixtureId::MixedMedia).into_project());
        let settings = Settings {
            hub: setting.hub,
            session,
            history: HistoryLimits::default(),
            events_from: setting.events_from,
            revisions_from: Revision(0),
            handles_from: 0,
        };
        let ports = Ports {
            clock: Arc::new(SystemClock::started_now()),
            files: Arc::new(DiskFiles),
            identities: Arc::new(Counted::default()),
            actions: setting.actions,
            resources: setting.resources,
            readings: setting.readings,
        };
        let run = SessionId::new(&name).unwrap();
        let host = Host::open_session(run, opened, settings, ports).unwrap();
        let session = host.session();
        let window = session.connect(Arrival {
            greeting: Greeting {
                version: VERSION,
                name: ClientName::new("Window").unwrap(),
                resume: None,
                deliveries: Vec::new(),
            },
            standing: Standing::Owner,
            kind: ClientKind::Window,
            deliveries: Vec::new(),
        });
        let window = window.unwrap().link;
        let is_over = Arc::new(AtomicBool::new(false));
        let keeper = keep(host.clone(), Arc::clone(&is_over));
        Self {
            door: Door::new(
                session.clone(),
                setting.door,
                vec![Delivery::Raw, Delivery::Encoded],
            ),
            host,
            session,
            window,
            passes: Vec::new(),
            // Имя сокета Unix не длиннее сотни знаков, поэтому папка лежит неглубоко. В Windows временная папка внутри личной.
            folder: std::env::temp_dir().join(format!("fcd-{name}")),
            is_over,
            keeper: Some(keeper),
        }
    }

    /// Заводит коннектор с этими правами и отдаёт его секрет.
    pub fn connector(&mut self, name: &str, grants: Vec<Grant>) -> Secret {
        self.connector_for(name, grants, &[])
    }

    pub fn connector_for(&mut self, name: &str, grants: Vec<Grant>, pages: &[&str]) -> Secret {
        let secret = secret_of(name);
        let connector = ConnectorId::new(name).unwrap();
        let rights = Rights::read(&DiskFiles, grants);
        self.host.load_rights(&connector, rights).unwrap();
        self.passes.push(Pass {
            connector,
            secret: SecretPrint::of(&secret),
            pages: pages
                .iter()
                .map(|page| Origin::new(page).unwrap())
                .collect(),
        });
        self.door.set_passes(self.passes.clone());
        secret
    }

    /// Владелец отобрал у коннектора всё.
    pub fn revoke(&mut self, name: &str) {
        let connector = ConnectorId::new(name).unwrap();
        let nothing = Rights::default();
        self.session
            .set_rights(self.window, &connector, nothing)
            .unwrap();
        self.passes.retain(|pass| pass.connector != connector);
        self.door.set_passes(self.passes.clone());
    }

    pub fn open_local(&self) -> LocalDoor {
        let place = LocalPlace {
            folder: self.folder.clone(),
            name: format!("editor.{}", LocalPlace::EXTENSION),
        };
        self.door.open_local(&place).unwrap()
    }

    pub fn open_web(&self) -> WebDoor {
        let place = WebPlace {
            address: Loopback::V4,
            port: 0,
        };
        self.door.open_web(place).unwrap()
    }

    pub fn document(&self) -> Project {
        self.session.view(self.window).unwrap().confirmed
    }

    pub fn markers(&self) -> usize {
        self.document().markers().len()
    }

    /// Правка владельца в окне.
    pub fn owner_marks(&self, seconds: f64) {
        let at = Time::try_from_secs_f64(seconds).unwrap();
        let marker = EditorCommand::AddMarker { at };
        self.session
            .apply(self.window, Place::MAIN, marker)
            .unwrap();
    }

    pub fn wait(&self, what: &str, ready: impl Fn() -> bool) {
        wait(what, ready);
    }
}

pub fn wait(what: &str, ready: impl Fn() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !ready() {
        assert!(Instant::now() < until, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.door.end_all();
        self.is_over.store(true, Ordering::Release);
        self.host.ear_for_tick().waker().wake();
        if let Some(keeper) = self.keeper.take() {
            let _ = keeper.join();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Сторож сроков: в программе это делает она сама.
fn keep(host: Host, is_over: Arc<AtomicBool>) -> JoinHandle<()> {
    let mut ear = host.ear_for_tick();
    std::thread::spawn(move || {
        while !is_over.load(Ordering::Acquire) {
            ear.wait_for_news(host.tick().unwrap_or(PATIENCE));
        }
    })
}

/// У каждого имени свой секрет, и подобрать его можно только по имени: проверкам этого хватает.
pub fn secret_of(name: &str) -> Secret {
    Secret::new(format!("secret-of-{name:-<33}")).unwrap()
}

pub fn allow(rights: &[Right]) -> Vec<Grant> {
    let grants = rights.iter().map(|right| grant(*right, Decision::Allow));
    grants.collect()
}

pub fn grant(right: Right, decision: Decision) -> Grant {
    Grant {
        right,
        decision,
        scope: Scope::default(),
    }
}

/// Читать и править.
pub const TO_EDIT: [Right; 3] = [Right::ReadProject, Right::ReadContent, Right::EditDirectly];
