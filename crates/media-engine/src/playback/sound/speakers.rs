//! Колонки глазами проигрывателя и потока звука: ручки, счётчики и запуск, который играет карта.
use super::{callback::CardControl, dial::Dial};
use crate::audio::{CardReport, PlayedRun, SoftEdge};
use std::sync::{Arc, Mutex, PoisonError};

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

#[derive(Default)]
pub(in crate::playback) struct Speakers {
    dial: Arc<Dial>,
    /// Замок делят только поток звука и те, кто спрашивает: у вызова карты сюда нет ссылки.
    run: Mutex<Option<Run>>,
}

impl Speakers {
    pub(in crate::playback) fn set_muted(&self, muted: bool) {
        self.dial.set_muted(muted);
    }

    pub(in crate::playback) fn is_muted(&self) -> bool {
        self.dial.is_muted()
    }

    pub(super) fn set_soft_edge(&self, edge: SoftEdge) {
        self.dial.set_soft_edge(edge);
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
        self.dial.count_return();
    }

    /// Карты больше нет, и играть ей нечего.
    pub(super) fn end_run(&self) {
        *self.lock_run() = None;
    }

    pub(super) fn report(&self) -> CardReport {
        CardReport {
            run: self.lock_run().as_ref().and_then(|run| {
                Some(PlayedRun {
                    start: run.start,
                    first_frame: run.first_frame,
                    sample_rate: run.sample_rate,
                    rate: run.rate,
                    frames: run.control.frames_of(run.generation)?,
                })
            }),
            ..self.dial.counted()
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
