//! Край снимка, пойманный за руку: чтение начинается ровно тогда, когда поток взял время, но записи ещё не
//! положил. Снаружи такое совпадение ловится один раз на сотни снимков.
use crate::{
    Interval, Label, Level, Limits, Loss, LossReason, Lost, Moment, Record, Recorder, Snapshot,
    Subsystem, Whose, ids::ThreadNumber, lane::Tenure, record::RawRecord,
};
use std::{num::NonZeroUsize, time::Duration};

static WORKER: Label = Label::thread(Subsystem::Jobs, "boundary.worker");
static STEP: Label = Label::new(Subsystem::Jobs, Level::Events, "boundary.step");

fn recorder() -> Option<Recorder> {
    let records_per_thread = NonZeroUsize::new(16)?;
    let limits = Limits {
        memory_bytes: Limits::memory_for(2, records_per_thread),
        records_per_thread,
    };
    Recorder::new(limits).ok()
}

fn tenure(recorder: &Recorder) -> Option<Tenure> {
    let lanes = recorder.lanes();
    lanes.take(lanes.number_thread(), Some(&WORKER), || recorder.now())
}

fn write_step(tenure: &Tenure, now: impl FnOnce() -> Moment) {
    tenure.push(&mut RawRecord::new(&STEP), Some(&WORKER), now);
}

fn being_written(tenure: &Tenure) -> Loss {
    Loss {
        whose: Whose::Thread(tenure.thread()),
        role: Some(&WORKER),
        reason: LossReason::BeingWritten,
        records: Lost::AtMost(1),
    }
}

fn times(snapshot: &Snapshot) -> Vec<Moment> {
    snapshot
        .records()
        .map(|record: Record| record.written)
        .collect()
}

fn until(to: Moment) -> Interval {
    Interval {
        from: to - Duration::from_secs(1),
        to,
        focus: to,
    }
}

#[test]
fn a_snapshot_taken_in_the_middle_of_a_record_names_who_was_writing_it() -> Result<(), &'static str>
{
    let recorder = recorder().ok_or("журнал не создан")?;
    let writing = tenure(&recorder).ok_or("кольца не досталось")?;
    write_step(&writing, || recorder.now());
    let mut caught = None;
    let mut capture = None;
    write_step(&writing, || {
        let written = recorder.now();
        let interval = until(recorder.now());
        // Время у записи уже есть, и оно внутри интервала, а самой записи в кольце ещё нет.
        let snapshot = recorder.snapshot(interval);
        assert_eq!(times(&snapshot).len(), 1);
        assert!(!snapshot.is_complete());
        assert_eq!(snapshot.losses, [being_written(&writing)]);
        caught = Some((written, interval));
        capture = recorder.capture(interval, 4096).ok();
        written
    });
    let (written, interval) = caught.ok_or("запись не собиралась")?;
    let mut capture = capture.ok_or("памяти нет")?;
    assert!(!capture.is_finished(), "ещё одной записи нужно дождаться");
    capture.collect();
    assert!(capture.is_finished());
    let snapshot = capture.finish();
    assert_eq!(times(&snapshot).last(), Some(&written));
    assert_eq!(times(&recorder.snapshot(interval)), times(&snapshot));
    assert!(snapshot.is_complete());
    Ok(())
}

#[test]
fn a_record_that_is_never_finished_does_not_hold_the_capture() -> Result<(), &'static str> {
    let recorder = recorder().ok_or("журнал не создан")?;
    let writing = tenure(&recorder).ok_or("кольца не досталось")?;
    write_step(&writing, || {
        let written = recorder.now();
        if let Ok(mut capture) = recorder.capture(until(recorder.now()), 4096) {
            capture.collect();
            capture.collect();
            let snapshot = capture.finish();
            assert!(snapshot.is_finished());
            assert_eq!(
                snapshot.losses,
                [being_written(&writing)],
                "названа один раз"
            );
        }
        written
    });
    Ok(())
}

#[test]
fn a_record_begun_after_the_reading_is_younger_than_it() -> Result<(), &'static str> {
    let recorder = recorder().ok_or("журнал не создан")?;
    let writing = tenure(&recorder).ok_or("кольца не досталось")?;
    let read_at = recorder.now() + Duration::from_secs(1);
    recorder.lanes().cut(read_at);
    // Часы этого ядра отстают от часов читателя.
    write_step(&writing, || recorder.now());
    let snapshot = recorder.snapshot(Interval {
        from: read_at,
        to: read_at + Duration::from_secs(1),
        focus: read_at,
    });
    let [written] = times(&snapshot)[..] else {
        return Err("запись одна");
    };
    assert!(written > read_at);
    Ok(())
}

#[test]
fn a_loss_being_counted_is_already_named() -> Result<(), &'static str> {
    let loss = |reason, records| Loss {
        whose: Whose::Thread(ThreadNumber(7)),
        role: Some(&WORKER),
        reason,
        records,
    };
    let recorder = recorder().ok_or("журнал не создан")?;
    let refusals = recorder.lanes().refusals();
    let place = refusals.claim(ThreadNumber(7));
    let mut interval = None;
    refusals.count(place, Some(&WORKER), || {
        let lost_at = recorder.now();
        let of_loss = until(recorder.now());
        let snapshot = recorder.snapshot(of_loss);
        assert_eq!(snapshot.losses, [loss(LossReason::NoRing, Lost::AtMost(1))]);
        interval = Some(of_loss);
        lost_at
    });
    let snapshot = recorder.snapshot(interval.ok_or("потерю не считали")?);
    assert!(snapshot.is_finished());
    assert_eq!(
        snapshot.losses,
        [loss(LossReason::NoRing, Lost::Exactly(1))]
    );
    Ok(())
}
