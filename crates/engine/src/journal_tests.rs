//! Что о себе записал один поток. Соседние проверки пишут в тот же журнал процесса, поэтому свои записи узнают по роли потока.
use std::{
    num::NonZeroUsize,
    sync::{Mutex, PoisonError},
    time::Duration,
};
use trace::{Label, Level, Limits, Record, Recorder, Subsystem};

static LISTENED: Label = Label::thread(Subsystem::Tools, "test.listened");
/// Поток послушали и отпустили.
static HEARD: Label = Label::thread(Subsystem::Tools, "test.heard");

/// Записи этого потока за время `work`. Роль у всех проверок одна, поэтому слушают они по очереди: иначе соседка, которая делает то
/// же самое, выдала бы свои записи за чужие.
pub fn while_doing<Done>(work: impl FnOnce() -> Done) -> (Done, Vec<Record>) {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let journal = journal();
    trace::name_thread(&LISTENED);
    let since = journal.now();
    let done = work();
    // Очередь пойдёт дальше, а поток ещё поработает: с прежней ролью его записи достались бы соседу.
    trace::name_thread(&HEARD);
    let own = records(since).into_iter();
    let own = own.filter(|record| record.role == Some(&LISTENED));
    (done, own.collect())
}

/// Все записи процесса с этого мига.
pub fn records(since: trace::Moment) -> Vec<Record> {
    let kept = journal().last(Duration::from_secs(600));
    let fresh = kept.records().filter(|record| record.written >= since);
    fresh.collect()
}

/// Журнал у процесса один: заводит его тот, кто пришёл первым.
pub fn journal() -> &'static Recorder {
    if trace::installed().is_none() {
        let limits = Limits {
            memory_bytes: 256 << 20,
            records_per_thread: NonZeroUsize::new(1 << 13).unwrap(),
        };
        let own = Recorder::new(limits).unwrap();
        own.set_every_level(Level::Telemetry);
        // Соседняя проверка могла успеть раньше: тогда берётся её журнал.
        let _already = trace::install(own);
    }
    let journal = trace::installed().unwrap();
    journal.set_every_level(Level::Telemetry);
    journal
}

pub fn whole(record: &Record, name: &str) -> i64 {
    let value = record
        .value(name)
        .unwrap_or_else(|| panic!("нет числа {name}: {record:?}"));
    match value.number {
        trace::Number::Whole(number) => number,
        trace::Number::Real(_) => panic!("здесь только целые"),
    }
}

/// Поток, который уже послушали, работает дальше, а слушают теперь другой. Его записей в чужом рассказе нет: иначе одна проба выглядела бы двумя.
#[test]
fn a_thread_heard_before_is_not_heard_with_another() {
    let story = || super::helper(super::Helper::EffectTrial).is_over(super::HelperIs::Done);
    let (go_on, waits) = std::sync::mpsc::channel();
    let (tell, done) = std::sync::mpsc::channel();
    let former = std::thread::spawn(move || {
        while_doing(|| ());
        tell.send(()).unwrap();
        waits.recv().unwrap();
        story();
        tell.send(()).unwrap();
    });
    done.recv().unwrap();
    let ((), told) = while_doing(|| {
        go_on.send(()).unwrap();
        done.recv().unwrap();
        story();
    });
    former.join().unwrap();
    // Одно начало и один конец.
    let own = told.iter().filter(|record| record.is(&super::HELPER));
    assert_eq!(own.count(), 2);
}
