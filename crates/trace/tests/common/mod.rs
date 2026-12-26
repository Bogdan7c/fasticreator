//! Общее для проверок журнала: журналы нужного размера и подсчёт дошедшего и потерянного.
#![allow(dead_code)] // Каждая проверка собирается отдельно и берёт отсюда своё.

use std::{collections::HashMap, num::NonZeroUsize};
use trace::{
    Batch, Label, Level, Limits, Loss, LossReason, Lost, Recorder, Subsystem, ThreadNumber, Whose,
    Writer,
};

pub static WORKER: Label = Label::thread(Subsystem::Jobs, "test.worker");
pub static STEP: Label =
    Label::new(Subsystem::Jobs, Level::Events, "test.step").with_values(&["index"]);

pub fn records(count: usize) -> NonZeroUsize {
    NonZeroUsize::new(count).unwrap()
}

pub fn limits(threads: usize, records_per_thread: usize) -> Limits {
    let records_per_thread = records(records_per_thread);
    Limits {
        memory_bytes: Limits::memory_for(threads, records_per_thread),
        records_per_thread,
    }
}

/// Журнал, в который пишется всё.
pub fn open_recorder(threads: usize, records_per_thread: usize) -> Recorder {
    let recorder = Recorder::new(limits(threads, records_per_thread)).unwrap();
    recorder.set_every_level(Level::Trace);
    recorder
}

/// Пишет шаги с номерами подряд.
pub fn write_steps(writer: &Writer, indices: std::ops::Range<u64>) {
    for index in indices {
        writer
            .event(&STEP)
            .value(trace::Value::count(index))
            .send()
            .unwrap();
    }
}

pub fn step_index(record: &trace::Record) -> u64 {
    match record.value("index").unwrap().number {
        trace::Number::Whole(index) => u64::try_from(index).unwrap(),
        trace::Number::Real(_) => panic!("номер шага целый"),
    }
}

/// Точные потери одного пишущего, вытесненные из кольца.
pub fn exactly_lost(losses: &[Loss], whose: Whose) -> u64 {
    let is_wanted = |loss: &&Loss| loss.whose == whose && loss.reason == LossReason::Displaced;
    losses
        .iter()
        .filter(is_wanted)
        .map(|loss| match loss.records {
            Lost::Exactly(records) => records,
            Lost::AtMost(_) => 0,
        })
        .sum()
}

/// Что один читатель узнал о каждом пишущем за всё время.
#[derive(Default)]
pub struct Tally {
    pub read: HashMap<ThreadNumber, u64>,
    pub lost: HashMap<ThreadNumber, u64>,
    pub forgotten: u64,
}

impl Tally {
    pub fn add(&mut self, batch: &Batch) {
        for record in &batch.records {
            *self.read.entry(record.thread).or_default() += 1;
        }
        for loss in &batch.losses {
            assert_eq!(loss.reason, LossReason::Displaced, "колец хватало всем");
            let Lost::Exactly(records) = loss.records else {
                panic!("читатель с начала журнала знает потери точно: {loss:?}");
            };
            match loss.whose {
                Whose::Thread(thread) => *self.lost.entry(thread).or_default() += records,
                Whose::Forgotten => self.forgotten += records,
            }
        }
    }

    pub fn of(&self, thread: ThreadNumber) -> u64 {
        let [read, lost] = [&self.read, &self.lost].map(|counts| counts.get(&thread));
        read.copied().unwrap_or_default() + lost.copied().unwrap_or_default()
    }
}
