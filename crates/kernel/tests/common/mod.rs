//! Общее для проверок ядра: пределы, часы в руках теста, стол с настоящей сессией, программа и зеркало клиента.
#![allow(dead_code)]
// Каждая проверка собирается отдельно и берёт отсюда своё.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

pub mod branch;
pub mod cut;
pub mod desk;
pub mod falling;
pub mod folder;
pub mod mirror;
pub mod program;
pub mod sight;

use kernel::*;
use protocol::*;
use std::{
    num::{NonZeroU32, NonZeroUsize},
    time::Duration,
};

pub const EVERY_TOPIC: [Topic; 8] = [
    Topic::Document,
    Topic::Jobs,
    Topic::Playback,
    Topic::Frames,
    Topic::Clients,
    Topic::Diagnostics,
    Topic::Settings,
    Topic::Shelves,
];

/// Начало проверок по календарю: любое число, лишь бы не ноль.
pub const START: u64 = 1_800_000_000;

/// Столько секунд прошло с начала проверки, по обоим счётам.
pub fn at(seconds: u64) -> Now {
    Now {
        running: Duration::from_secs(seconds),
        unix_seconds: START + seconds,
    }
}

pub fn limits() -> HubLimits {
    HubLimits {
        clients: ClientLimits {
            guests: 8,
            remembered: 4,
            remembered_for: Duration::from_secs(60),
            gestures: 2,
            refusals: 8,
            same_refusal_after: Duration::from_secs(10),
        },
        events: EventLimits {
            waiting: NonZeroUsize::new(64).unwrap(),
            kept: 256,
        },
        questions: QuestionLimits {
            waiting: 2,
            answer_within: Duration::from_secs(30),
            answer_kept: Duration::from_secs(20),
        },
        operations: OperationLimits {
            answers: 64,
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

pub fn hub() -> Hub {
    hub_with(limits())
}

/// Проект, с которого начинает хаб.
pub fn project() -> ProjectId {
    ProjectId::new("film").unwrap()
}

pub fn hub_with(limits: HubLimits) -> Hub {
    Hub::new(SessionId::new("run-1").unwrap(), project(), limits)
}

pub fn arrival(name: &str, standing: Standing) -> Arrival {
    let deliveries = vec![Delivery::Shared, Delivery::Raw];
    Arrival {
        greeting: Greeting {
            version: VERSION,
            name: ClientName::new(name).unwrap(),
            resume: None,
            deliveries: deliveries.clone(),
        },
        standing,
        kind: ClientKind::Program,
        deliveries,
    }
}

/// Тот же клиент после обрыва: называет запуск ядра и свой прежний номер.
pub fn comes_back(mut arrival: Arrival, session: &SessionId, client: ClientId) -> Arrival {
    arrival.greeting.resume = Some(Resume {
        session: session.clone(),
        client,
    });
    arrival
}

pub fn connector(name: &str) -> ConnectorId {
    ConnectorId::new(name).unwrap()
}

pub fn guest(name: &str) -> Standing {
    Standing::Guest(connector(name))
}

pub fn join_owner(hub: &mut Hub, now: Now) -> Link {
    let arrival = arrival("Window", Standing::Owner);
    hub.connect(arrival, now).unwrap().link
}

/// Первый клиент своего коннектора: права владелец записал заранее.
pub fn join_guest(hub: &mut Hub, name: &str, grants: Vec<Grant>, now: Now) -> Link {
    hub.load_rights(&connector(name), rights(grants), now)
        .unwrap();
    join_again(hub, name, now)
}

/// Ещё одно подключение через уже известный коннектор, без ссылки на прежнее место.
pub fn join_again(hub: &mut Hub, name: &str, now: Now) -> Link {
    let arrival = arrival(name, guest(name));
    hub.connect(arrival, now).unwrap().link
}

pub fn rights(grants: Vec<Grant>) -> Rights {
    let rights = Rights::read(&DiskFiles, grants);
    assert_eq!(rights.problems(), []);
    rights
}

pub fn allow(right: Right) -> Grant {
    grant(right, Decision::Allow)
}

/// Выдача без ограничений. Права на файлы всегда выдают на папку, поэтому им названа вся файловая система.
pub fn grant(right: Right, decision: Decision) -> Grant {
    let mut scope = Scope::default();
    if names_a_place(right) && decision != Decision::Deny {
        scope.folders = every_root();
    }
    Grant {
        right,
        decision,
        scope,
    }
}

/// Корни всех дисков, на которых проверки держат файлы. В Windows «вся файловая система» — не один корень: временная папка и сам
/// репозиторий бывают на разных дисках, и право на `/` — это право только на нынешний.
fn every_root() -> Vec<String> {
    let places = [std::env::temp_dir(), std::path::absolute("/").unwrap()];
    let roots = places.iter().filter_map(|place| place.ancestors().last());
    let mut roots: Vec<String> = roots.map(|root| root.display().to_string()).collect();
    roots.dedup();
    roots
}

pub fn listen(hub: &mut Hub, link: Link, topics: &[Topic], now: Now) {
    let wanted = Subscribe {
        topics: topics.to_vec(),
        after: None,
    };
    hub.subscribe(link, &wanted, now).unwrap();
}

pub fn listen_after(hub: &mut Hub, link: Link, topics: &[Topic], after: EventNumber, now: Now) {
    let wanted = Subscribe {
        topics: topics.to_vec(),
        after: Some(after),
    };
    hub.subscribe(link, &wanted, now).unwrap();
}

/// Всё, что клиент может прочитать сейчас.
pub fn hear(hub: &mut Hub, link: Link, now: Now) -> Batch {
    let batch = hub.read_events(link, usize::MAX, now).unwrap();
    assert!(!batch.has_more);
    batch
}

pub fn bodies(batch: &Batch) -> Vec<&EventBody> {
    batch.events.iter().map(|event| &event.body).collect()
}

pub fn edited(variant: u64, revision: u64) -> EventBody {
    EventBody::Edited {
        variant: VariantId(variant),
        revision: Revision(revision),
        label: format!("Rename to secret {revision}"),
        touched: Vec::new(),
        from_variant: None,
    }
}

pub fn playback(position: u64) -> EventBody {
    EventBody::Playback {
        variant: VariantId(1),
        state: Value::from(position),
    }
}

pub fn frame(variant: u64) -> EventBody {
    EventBody::Frame {
        variant: VariantId(variant),
        revision: Revision(1),
        shown: Shown::OnScreen,
        late_by_us: None,
    }
}

pub fn from_kernel(body: EventBody) -> News {
    News::new(Cause::kernel(), body)
}

pub fn operation(id: &str) -> OperationId {
    OperationId::new(id).unwrap()
}

pub fn code<Answer>(answer: Result<Answer, Refusal>) -> (RefusalCode, String) {
    let Err(refusal) = answer else {
        panic!("ждали отказа");
    };
    let reason = refusal.reason.map(String::from).unwrap_or_default();
    (refusal.code, reason)
}

pub fn picture(bytes: u64, keep_for: Duration) -> Offer {
    Offer {
        variant: VariantId(1),
        revision: Revision(1),
        shape: ResourceShape::Buffer {
            bytes,
            stride: 4,
            meaning: "test".to_owned(),
        },
        delivery: Delivery::Raw,
        cost: CopyCost {
            on_card: 1,
            to_processor: 1,
            bytes,
        },
        is_draft: false,
        inputs: String::new(),
        lacking: Vec::new(),
        keep_for,
    }
}

/// Случайные числа с известным началом: упавшую последовательность можно повторить.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % most
    }

    pub fn pick<'a, Item>(&mut self, items: &'a [Item]) -> Option<&'a Item> {
        if items.is_empty() {
            return None;
        }
        items.get(usize::try_from(self.below(items.len() as u64)).unwrap())
    }
}
