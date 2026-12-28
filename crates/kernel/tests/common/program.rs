//! Программа в миниатюре: заводит работы и отдаёт кадры. Считает всё, что отдала.
use super::{desk::capability, picture};
use kernel::*;
use protocol::*;
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// Действие, которое только заводит работу, какую попросили.
pub struct Orders;

pub const ORDER: &str = "test.order";
/// Вид работы, которую оно заводит.
pub const PROBE: &str = "media.probe";

pub fn order(priority: Priority, after: &[JobId]) -> Value {
    json!({ "priority": priority, "after": after })
}

impl Actions for Orders {
    fn list(&self) -> Vec<Capability> {
        vec![capability(ORDER, CapabilityKind::Job, vec![Right::Export])]
    }

    fn perform(&self, _: &Asked, _: &str, input: &Value) -> Result<Acted, Refusal> {
        let priority = serde_json::from_value(input["priority"].clone()).unwrap();
        let mut order = JobOrder::new(PROBE, priority);
        order.after = serde_json::from_value(input["after"].clone()).unwrap();
        order.versions = InputVersions::from([("media".to_owned(), 1)]);
        // Экспорт, поставленный на ночь: заказчику его дожидаться незачем.
        order.when_client_leaves = WhenClientLeaves::Finish;
        Ok(Acted::Ordered(Box::new(order)))
    }
}

/// Кадры, которые помнят, сколько их ещё держат и сколько уже вернулось.
#[derive(Clone, Default)]
pub struct Frames(Arc<Count>);

#[derive(Default)]
struct Count {
    given: AtomicU64,
    returned: AtomicU64,
}

pub struct Held(Arc<Count>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.returned.fetch_add(1, Ordering::SeqCst);
    }
}

impl Frames {
    pub fn given(&self) -> u64 {
        self.0.given.load(Ordering::SeqCst)
    }

    /// Сколько кадров сейчас живо.
    pub fn held(&self) -> u64 {
        self.given() - self.0.returned.load(Ordering::SeqCst)
    }
}

/// Кадр на столько байт и на столько микросекунд.
pub fn frame(bytes: u64, keep_for: Duration) -> Request {
    let keep_for = u64::try_from(keep_for.as_micros()).unwrap();
    Request::Acquire {
        resource: "frame".to_owned(),
        input: json!({ "bytes": bytes, "keep_for": keep_for }),
        place: Place::root(super::desk::MAIN),
    }
}

impl Resources for Frames {
    fn prepare<'a>(&'a self, Wanted { input, .. }: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        let keep_for = Duration::from_micros(input["keep_for"].as_u64().unwrap());
        let bytes = input["bytes"].as_u64().unwrap();
        Ok(Prepared::new(bytes, move |_| {
            self.0.given.fetch_add(1, Ordering::SeqCst);
            Ok(Supply {
                offer: picture(bytes, keep_for),
                resource: Arc::new(Held(self.0.clone())),
            })
        }))
    }
}
