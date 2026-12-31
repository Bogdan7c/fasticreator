//! Проверки изнутри: что делается под замком и что бывает, когда внутри или рядом что-то падает.
//!
//! В этой сборке каждый вход под замок сам сверяет, что документ внутри не обходили ([`Session::within`]). Поэтому любая
//! проверка отсюда заодно следит и за этим.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod bases;
mod crashes;
mod left_over;
mod under_lock;

use super::*;
use crate::{
    Arrival, Cause, ClientLimits, Clock, DiskFiles, EventLimits, HubLimits, LeaseLimits, Link, Now,
    OperationLimits, QuestionLimits, QueueLimits, Rights, SessionLimits, Standing,
};
use document::{
    editor::HistoryLimits,
    model::{
        fixtures::{Fixture, FixtureId},
        identity::{IdentitySource, ProjectId as Identity},
        project::Project,
    },
};
use protocol::{
    ClientKind, ClientName, Command, ConnectorId, Decision, Delivery, Edit, EditMode, EventNumber,
    Grant, Greeting, OperationId, Place, Request, RequestId, Revision, Right, Scope, ServerMessage,
    SessionId, VERSION, VariantId,
};
use serde_json::json;
use std::{
    num::{NonZeroU32, NonZeroU64, NonZeroUsize},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

/// Каждый взгляд — новая миллисекунда.
#[derive(Default)]
struct Ticking(AtomicU64);

impl Clock for Ticking {
    fn now(&self) -> Now {
        let passed = self.0.fetch_add(1, Ordering::Relaxed);
        Now {
            running: Duration::from_millis(passed),
            unix_seconds: 1_800_000_000,
        }
    }
}

#[derive(Debug, Default)]
struct Counted(AtomicU64);

impl IdentitySource for Counted {
    fn fresh(&self) -> Identity {
        Identity::from_random(u128::from(self.0.fetch_add(1, Ordering::Relaxed) + 1))
    }
}

struct Table {
    host: Host,
    session: Session,
    window: Link,
}

fn hub_limits() -> HubLimits {
    HubLimits {
        clients: ClientLimits {
            guests: 16,
            remembered: 16,
            remembered_for: Duration::from_secs(60),
            gestures: 2,
            refusals: 8,
            same_refusal_after: Duration::from_secs(10),
        },
        events: EventLimits {
            waiting: NonZeroUsize::new(256).unwrap(),
            kept: 256,
        },
        questions: QuestionLimits {
            waiting: 2,
            answer_within: Duration::from_secs(30),
            answer_kept: Duration::from_secs(20),
        },
        operations: OperationLimits {
            answers: 256,
            kept_for: Duration::from_secs(600),
            forgotten: 1000,
        },
        jobs: QueueLimits {
            waiting_per_connector: 16,
            waiting_from_kernel: 32,
            finished_kept: 64,
            jobs_in_series: 512,
            background_turn: NonZeroU32::new(3).unwrap(),
            progress_every: Duration::ZERO,
        },
        leases: LeaseLimits {
            per_client: 4,
            bytes_per_client: 1 << 20,
            bytes_in_all: u64::MAX,
            longest: Duration::from_secs(5),
        },
    }
}

impl Table {
    fn new(fixture: FixtureId, history: HistoryLimits, actions: Arc<dyn Actions>) -> Self {
        Self::on(fixture, history, |ports| Ports { actions, ..ports })
    }

    fn on(fixture: FixtureId, history: HistoryLimits, ports: impl FnOnce(Ports) -> Ports) -> Self {
        let settings = Settings {
            hub: hub_limits(),
            session: SessionLimits {
                attempts: NonZeroU32::new(16).unwrap(),
                conflicts_told: 8,
                objects_told: 4,
                awaited_per_client: 4,
                chores_at_once: 4,
                commands_in_edit: 100,
                variants: 16,
                largest_message_bytes: 1 << 20,
                largest_piece_bytes: NonZeroU64::new(1 << 16).unwrap(),
                requests_at_once: 8,
            },
            history,
            events_from: EventNumber(0),
            revisions_from: Revision(0),
            handles_from: 0,
        };
        let ports = ports(Ports {
            clock: Arc::new(Ticking::default()),
            files: Arc::new(DiskFiles),
            identities: Arc::new(Counted::default()),
            actions: Arc::new(NothingHere),
            resources: Arc::new(NothingHere),
            readings: Arc::new(NothingHere),
        });
        let opened = opened(fixture);
        let name = SessionId::new("run").unwrap();
        let host = Host::open_session(name, opened, settings, ports).unwrap();
        let session = host.session();
        let window = session.connect(arrival("window", Standing::Owner));
        Self {
            window: window.unwrap().link,
            host,
            session,
        }
    }

    fn small() -> Self {
        let limits = HistoryLimits::default();
        Self::new(FixtureId::MixedMedia, limits, Arc::new(NothingHere))
    }

    fn join(&self, name: &str) -> Link {
        let connector = ConnectorId::new(name).unwrap();
        let grants = Right::ALL.iter().map(|right| Grant {
            right: *right,
            decision: Decision::Allow,
            scope: Scope::default(),
        });
        let rights = Rights::read(&DiskFiles, grants.collect());
        self.host.load_rights(&connector, rights).unwrap();
        let arrival = arrival(name, Standing::Guest(connector));
        self.session.connect(arrival).unwrap().link
    }

    fn ask(&self, link: Link, request: Request) -> ServerMessage {
        self.session.handle(link, RequestId(1), request)
    }

    fn document(&self) -> Project {
        self.session.view(self.window).unwrap().confirmed
    }

    fn clips(&self) -> Vec<String> {
        let document = self.document();
        let clips = document.tracks().iter().flat_map(|track| track.clips());
        clips
            .map(|clip| format!("clip:{}", clip.id().value()))
            .collect()
    }

    fn edit(&self, link: Link, key: &str, commands: Vec<Command>) -> ServerMessage {
        self.ask(
            link,
            Request::Edit(edit(key, self.host.revision(), commands)),
        )
    }
}

fn opened(fixture: FixtureId) -> Opened {
    Opened::new(Fixture::load(fixture).into_project())
}

fn arrival(name: &str, standing: Standing) -> Arrival {
    Arrival {
        greeting: Greeting {
            version: VERSION,
            name: ClientName::new(name).unwrap(),
            resume: None,
            deliveries: vec![Delivery::Raw],
        },
        standing,
        kind: ClientKind::Program,
        deliveries: vec![Delivery::Raw],
    }
}

fn edit(key: &str, expected: Revision, commands: Vec<Command>) -> Edit {
    Edit {
        operation: operation(key),
        place: Place::root(VariantId::MAIN),
        expected,
        reads: Vec::new(),
        commands,
        mode: EditMode::Apply,
        label: None,
    }
}

fn operation(key: &str) -> OperationId {
    OperationId::new(key).unwrap()
}

fn fade(clip: &str, opacity: f64) -> Command {
    Command {
        op: "clip.set_look".to_owned(),
        input: json!({ "clip": clip, "look": { "opacity": opacity } }),
        created_as: None,
    }
}
