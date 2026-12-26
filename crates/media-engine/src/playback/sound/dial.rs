//! Ручки человека и счётчики, которые видны вызову карты. Замков здесь нет и быть не может: это
//! проверяет сторож в тестах.
use crate::audio::{CardReport, SoftEdge};
use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Duration,
};

/// Одни атомики: вызов карты ждать не может.
#[derive(Debug)]
pub(super) struct Dial {
    /// Не слышно, но индикатор и часы продолжают работать.
    muted: AtomicBool,
    /// Длина [`SoftEdge`] в наносекундах.
    soft_edge: AtomicU64,
    shortages: AtomicU64,
    missing_frames: AtomicU64,
    xruns: AtomicU64,
    reroutes: AtomicU64,
    returns: AtomicU64,
    is_realtime_denied: AtomicBool,
}

impl Default for Dial {
    fn default() -> Self {
        Self {
            muted: AtomicBool::default(),
            soft_edge: AtomicU64::new(nanoseconds(SoftEdge::default())),
            shortages: AtomicU64::default(),
            missing_frames: AtomicU64::default(),
            xruns: AtomicU64::default(),
            reroutes: AtomicU64::default(),
            returns: AtomicU64::default(),
            is_realtime_denied: AtomicBool::default(),
        }
    }
}

fn nanoseconds(edge: SoftEdge) -> u64 {
    // Длина края ограничена, поэтому помещается всегда.
    edge.length().as_nanos() as u64
}

impl Dial {
    pub(super) fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    pub(super) fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub(super) fn soft_edge(&self) -> SoftEdge {
        SoftEdge::new(Duration::from_nanos(self.soft_edge.load(Ordering::Relaxed)))
    }

    pub(super) fn set_soft_edge(&self, edge: SoftEdge) {
        self.soft_edge.store(nanoseconds(edge), Ordering::Relaxed);
    }

    /// Карта попросила больше, чем было: `missing` отсчётов прозвучат тишиной.
    pub(super) fn count_shortage(&self, missing: usize) {
        self.shortages.fetch_add(1, Ordering::Relaxed);
        self.missing_frames
            .fetch_add(missing as u64, Ordering::Relaxed);
    }

    pub(super) fn count_xrun(&self) {
        self.xruns.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn count_reroute(&self) {
        self.reroutes.fetch_add(1, Ordering::Relaxed);
    }

    /// Пропавшая карта вернулась посреди игры.
    pub(super) fn count_return(&self) {
        self.returns.fetch_add(1, Ordering::Relaxed);
    }

    pub(super) fn note_realtime_denied(&self) {
        self.is_realtime_denied.store(true, Ordering::Relaxed);
    }

    /// Показания счётчиков. Что карта играет сейчас, здесь не знают.
    pub(super) fn counted(&self) -> CardReport {
        let count = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        CardReport {
            shortages: count(&self.shortages),
            missing_frames: count(&self.missing_frames),
            xruns: count(&self.xruns),
            reroutes: count(&self.reroutes),
            returns: count(&self.returns),
            is_realtime_denied: self.is_realtime_denied.load(Ordering::Relaxed),
            run: None,
        }
    }
}
