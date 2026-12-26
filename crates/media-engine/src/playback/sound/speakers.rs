//! Общее у проигрывателя, потока звука и вызова карты: выключатель человека и счётчики.
use super::callback::CardControl;
use crate::audio::{CardReport, PlayedRun, SoftEdge};
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

/// Всё, что трогает вызов карты. Только атомики: ждать ему нельзя.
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
    pub(super) fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub(super) fn soft_edge(&self) -> SoftEdge {
        SoftEdge::new(Duration::from_nanos(self.soft_edge.load(Ordering::Relaxed)))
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

    pub(super) fn note_realtime_denied(&self) {
        self.is_realtime_denied.store(true, Ordering::Relaxed);
    }
}

/// Запуск, который карта играет, и откуда узнать, сколько она забрала.
struct Run {
    start: u64,
    first_frame: i64,
    sample_rate: u32,
    rate: f64,
    control: Arc<CardControl>,
    /// Поколение буфера карты, которому принадлежат её отсчёты.
    generation: u64,
}

/// Колонки глазами проигрывателя.
#[derive(Default)]
pub(in crate::playback) struct Speakers {
    dial: Arc<Dial>,
    /// Замок делят только поток звука и те, кто спрашивает: у вызова карты сюда нет ссылки.
    run: Mutex<Option<Run>>,
}

impl Speakers {
    pub(in crate::playback) fn set_muted(&self, muted: bool) {
        self.dial.muted.store(muted, Ordering::Relaxed);
    }

    pub(super) fn set_soft_edge(&self, edge: SoftEdge) {
        self.dial
            .soft_edge
            .store(nanoseconds(edge), Ordering::Relaxed);
    }

    pub(super) fn soft_edge(&self) -> SoftEdge {
        self.dial.soft_edge()
    }

    pub(super) fn dial(&self) -> Arc<Dial> {
        self.dial.clone()
    }

    /// Карта начинает новый запуск; её буфер уже пуст.
    pub(super) fn begin_run(&self, about: PlayedRun, control: Arc<CardControl>) {
        *self.lock_run() = Some(Run {
            start: about.start,
            first_frame: about.first_frame,
            sample_rate: about.sample_rate,
            rate: about.rate,
            generation: control.generation(),
            control,
        });
    }

    /// Пропавшая карта вернулась посреди игры.
    pub(super) fn count_return(&self) {
        self.dial.returns.fetch_add(1, Ordering::Relaxed);
    }

    /// Карты больше нет, и играть ей нечего.
    pub(super) fn end_run(&self) {
        *self.lock_run() = None;
    }

    pub(super) fn report(&self) -> CardReport {
        let count = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        CardReport {
            shortages: count(&self.dial.shortages),
            missing_frames: count(&self.dial.missing_frames),
            xruns: count(&self.dial.xruns),
            reroutes: count(&self.dial.reroutes),
            returns: count(&self.dial.returns),
            is_realtime_denied: self.dial.is_realtime_denied.load(Ordering::Relaxed),
            run: self.lock_run().as_ref().and_then(|run| {
                Some(PlayedRun {
                    start: run.start,
                    first_frame: run.first_frame,
                    sample_rate: run.sample_rate,
                    rate: run.rate,
                    frames: run.control.frames_of(run.generation)?,
                })
            }),
        }
    }

    fn lock_run(&self) -> std::sync::MutexGuard<'_, Option<Run>> {
        self.run.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Занимает замок, к которому вызов карты не вправе прикасаться.
    #[cfg(test)]
    pub(super) fn occupy(&self) -> impl Sized + '_ {
        self.lock_run()
    }
}
