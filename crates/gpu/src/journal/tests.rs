//! Журнал для проверок внутри крейта. У процесса он один, поэтому заводят его один раз, а слушают по очереди. Проверки
//! без журнала идут рядом и тоже в него пишут, поэтому каждая слышит только свой поток.
#![allow(clippy::unwrap_used)]
use std::{
    num::NonZeroUsize,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use trace::{Id, Label, Level, Limits, Record, Recorder, Subsystem, ThreadNumber};

static HERE: Label = Label::new(Subsystem::Card, Level::Events, "test.here");

/// Пока ответ жив, другие проверки с журналом ждут. Уровень остальным мешать не должен: потом журнал снова молчит.
pub(crate) struct Listening {
    recorder: &'static Recorder,
    thread: ThreadNumber,
    _alone: MutexGuard<'static, ()>,
}

pub(crate) fn listen(level: Level) -> Listening {
    static ALONE: Mutex<()> = Mutex::new(());
    let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let recorder = trace::installed().unwrap_or_else(|| {
        let records_per_thread = NonZeroUsize::new(1024).unwrap();
        let recorder = Recorder::new(Limits {
            memory_bytes: Limits::memory_for(64, records_per_thread),
            records_per_thread,
        });
        trace::install(recorder.unwrap()).unwrap();
        trace::installed().unwrap()
    });
    recorder.set_every_level(level);
    let here = trace::event(&HERE).send().unwrap();
    let told = recorder.last(Duration::from_secs(60));
    let here = told.records().find(|one| one.id == here).unwrap();
    Listening {
        recorder,
        thread: here.thread,
        _alone: alone,
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.recorder.set_every_level(Level::Off);
    }
}

impl Listening {
    /// Всё, что этот поток записал с этой меткой, по порядку.
    pub(crate) fn told(&self, label: &'static Label) -> Vec<Record> {
        let told = self.recorder.last(Duration::from_secs(600));
        let mine = told.records().filter(|one| one.thread == self.thread);
        mine.filter(|one| one.is(label)).collect()
    }

    /// Всё, что записано об этом предмете.
    pub(crate) fn told_about(&self, subject: impl Into<Id>) -> Vec<Record> {
        let subject = subject.into();
        let told = self.recorder.last(Duration::from_secs(600));
        told.records().filter(|one| one.is_about(subject)).collect()
    }
}
