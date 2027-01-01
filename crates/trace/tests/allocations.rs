//! Запись не выделяет память: ни выключенная, ни включённая. Считает настоящий распределитель программы.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{limits, open_recorder};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    time::{Duration, Instant},
};
use trace::{
    FrameId, JobId, Label, Level, Loss, LossReason, Lost, OperationId, Recorder, Start, Subsystem,
    Value, Writer,
};

static CALLBACK: Label = Label::thread(Subsystem::Sound, "test.sound_callback");
static UNDERRUN: Label = Label::new(Subsystem::Sound, Level::Events, "test.underrun");
static DECODE: Label = Label::new(Subsystem::Decoding, Level::Telemetry, "test.decode");
static QUEUE: Label = Label::new(Subsystem::Jobs, Level::Telemetry, "test.queue");

thread_local! {
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

/// Считает обращения только своего потока: соседние проверки идут рядом и числа не портят.
struct Counting;

fn count_one() {
    ALLOCATIONS.set(ALLOCATIONS.get() + 1);
}

// SAFETY: вся работа отдана системному распределителю, счётчик памяти не касается.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_one();
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count_one();
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count_one();
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.realloc(block, layout, new_size) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // Освобождать память в потоке звука нельзя так же, как и брать.
        count_one();
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn allocations_in(work: impl FnOnce()) -> u64 {
    let before = ALLOCATIONS.get();
    work();
    ALLOCATIONS.get() - before
}

/// Все виды записи в кольцо нынешнего потока.
fn write_everything_here(number: u64) {
    let asked = Instant::now();
    let mut decode = trace::event(&DECODE).about(JobId::new(number)).start();
    decode.value(Value::bytes(number));
    decode.caused_by(OperationId::new(number));
    let underrun = trace::event(&UNDERRUN)
        .about(FrameId::new(number))
        .caused_by(decode.id())
        .value(Value::duration(Duration::from_micros(number)))
        .send();
    decode.end();
    trace::event(&QUEUE).value(Value::count(number)).sample();
    trace::event(&DECODE)
        .caused_by(underrun)
        .span(asked, Instant::now());
}

const RECORDS_OF_EVERYTHING: u64 = 6;

/// То же в отдельное кольцо.
fn write_everything_to(writer: &Writer, number: u64) {
    let mut decode = writer.event(&DECODE).about(JobId::new(number)).start();
    decode.value(Value::bytes(number));
    writer.event(&UNDERRUN).caused_by(decode.id()).send();
    decode.end();
    writer.event(&QUEUE).value(Value::count(number)).sample();
}

#[test]
fn the_counter_itself_sees_allocations() {
    let allocated = allocations_in(|| drop(std::hint::black_box(vec![1_u8; 100])));
    assert_eq!(allocated, 2, "взяли и отдали");
}

#[test]
fn the_shared_journal_allocates_only_the_ring_of_a_new_thread() {
    // Общий журнал один на процесс, поэтому вся его жизнь — в одной проверке.
    let nothing_yet = allocations_in(|| {
        trace::name_thread(&CALLBACK);
        write_everything_here(0);
    });
    assert_eq!(nothing_yet, 0, "журнала ещё нет");

    trace::install(Recorder::new(limits(1, 512)).unwrap()).unwrap();
    let recorder = trace::installed().unwrap();
    let switched_off = allocations_in(|| (0..1000).for_each(write_everything_here));
    assert_eq!(switched_off, 0, "запись выключена");
    let status = recorder.status();
    assert_eq!((status.written, status.threads_writing), (0, 0));

    recorder.set_every_level(Level::Telemetry);
    trace::declare(&[&CALLBACK, &UNDERRUN, &DECODE, &QUEUE]);
    let first = allocations_in(|| write_everything_here(0));
    assert!((1..=4).contains(&first), "кольцо нового потока: {first}");
    // Кольцо обернулось много раз: вытеснение тоже ничего не берёт и не отдаёт.
    let switched_on = allocations_in(|| (0..5000).for_each(write_everything_here));
    assert_eq!(switched_on, 0, "запись включена");
    assert_eq!(recorder.status().written, 5001 * RECORDS_OF_EVERYTHING);

    // Второму потоку кольца не хватило: он ничего не берёт, а потеря посчитана.
    std::thread::scope(|scope| {
        let refused = scope.spawn(|| allocations_in(|| (0..100).for_each(write_everything_here)));
        assert_eq!(refused.join().unwrap(), 0);
    });
    // У отрезков потеряны и начало, и конец.
    let refused = 100 * RECORDS_OF_EVERYTHING;
    assert_eq!(recorder.status().unplaced, refused);
    let losses = recorder.last(Duration::from_secs(5)).losses;
    let is_refused = |loss: &&Loss| loss.reason == LossReason::NoRing;
    let counted: Vec<Lost> = losses
        .iter()
        .filter(is_refused)
        .map(|loss| loss.records)
        .collect();
    assert_eq!(counted, [Lost::Exactly(refused)]);
}

#[test]
fn a_writer_taken_in_advance_never_allocates_not_even_for_its_first_record() {
    let recorder = open_recorder(1, 64);
    let writer = recorder.writer(&CALLBACK).unwrap();
    trace::declare(&[&UNDERRUN, &DECODE, &QUEUE]);
    std::thread::scope(|scope| {
        let callback = scope.spawn(move || {
            let allocated = allocations_in(|| {
                (0..1000).for_each(|number| write_everything_to(&writer, number))
            });
            (allocated, writer)
        });
        let (allocated, _writer) = callback.join().unwrap();
        assert_eq!(allocated, 0);
    });
    assert_eq!(recorder.status().written, 4000);
}

/// Первая запись после тишины будит того, кто журнал читает, — тоже без памяти.
#[test]
fn waking_a_sleeping_reader_allocates_nothing() {
    let recorder = open_recorder(1, 64);
    let writer = recorder.writer(&CALLBACK).unwrap();
    trace::declare(&[&UNDERRUN]);
    let (asleep, is_asleep) = std::sync::mpsc::channel();
    let reader = recorder.reader(Start::Now);
    std::thread::scope(|scope| {
        let sleeper = scope.spawn(move || {
            let nap = reader.nap().expect("журнал пуст");
            asleep.send(()).unwrap();
            nap.sleep(None);
        });
        is_asleep.recv().unwrap();
        let allocated = allocations_in(|| {
            writer.event(&UNDERRUN).send();
        });
        assert_eq!(allocated, 0);
        sleeper.join().unwrap();
    });
}
