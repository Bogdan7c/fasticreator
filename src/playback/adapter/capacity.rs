//! Физическая capacity измеряется source-work slots, а не числом запросов.
//! Один слот включает preparation, worker с bounded decode и его ресурсы.
use super::WakeHook;
use std::{
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

struct Budget {
    limit: NonZeroUsize,
    live: AtomicUsize,
    wake: WakeHook,
}
#[derive(Clone)]
pub struct PhysicalCapacity(Arc<Budget>);
impl PhysicalCapacity {
    pub fn new(limit: NonZeroUsize, wake: WakeHook) -> Self {
        Self(Arc::new(Budget {
            limit,
            live: AtomicUsize::new(0),
            wake,
        }))
    }
    pub fn limit(&self) -> usize {
        self.0.limit.get()
    }
    pub fn occupied(&self) -> usize {
        self.0.live.load(Ordering::Acquire)
    }
    pub(super) fn try_reserve(&self) -> Option<PhysicalWorkPermit> {
        self.0
            .live
            .try_update(Ordering::AcqRel, Ordering::Acquire, |live| {
                if live < self.limit() {
                    Some(live + 1)
                } else {
                    None
                }
            })
            .ok()?;
        Some(PhysicalWorkPermit(Arc::new(Reservation(self.0.clone()))))
    }
}
struct Reservation(Arc<Budget>);
impl Drop for Reservation {
    fn drop(&mut self) {
        self.0.live.fetch_sub(1, Ordering::AcqRel);
        // Последний физический owner освободился: retry можно делать без input.
        self.0.wake.wake();
    }
}
/// Клоны относятся к ОДНОМУ слоту. Factory обязана передать клон каждому
/// внешнему owner, переживающему transaction: до join и возврата leases.
/// Drop logical request/receipt не разрешает освобождать живой worker.
#[derive(Clone)]
pub struct PhysicalWorkPermit(#[allow(dead_code)] Arc<Reservation>);
