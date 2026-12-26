//! Сторож памяти: вызов карты её не выделяет и не освобождает. И не ждёт занятых замков самого
//! проигрывателя; любой другой замок ловит `lock_free`.
use super::*;
use crate::playback::{Session, Shared};
use crate::test_support::{CANVAS, timeline};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    sync::{Condvar, Mutex, mpsc},
};

/// Память всех тестов крейта: обычная, но потоку под присмотром считает обращения.
struct WatchedMemory;

thread_local! {
    /// Сколько раз поток обратился к памяти. `None` — за ним не смотрят.
    static CALLS: Cell<Option<usize>> = const { Cell::new(None) };
}

fn note_call() {
    // Поток, который уже завершается, свою ячейку потерял: за ним и не смотрят.
    let _ = CALLS.try_with(|calls| calls.set(calls.get().map(|count| count + 1)));
}

// SAFETY: всю работу делает системная память с теми же аргументами; счётчик её не трогает.
unsafe impl GlobalAlloc for WatchedMemory {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_call();
        // SAFETY: условия вызова те же, что у нашего.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        note_call();
        // SAFETY: память выделил `System` в `alloc` этого же типа.
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note_call();
        // SAFETY: условия вызова те же, что у нашего.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        note_call();
        // SAFETY: память выделил `System` в `alloc` этого же типа.
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static MEMORY: WatchedMemory = WatchedMemory;

/// Сколько раз `work` выделяла, меняла и освобождала память.
fn memory_calls(work: impl FnOnce()) -> usize {
    CALLS.set(Some(0));
    work();
    CALLS.replace(None).unwrap_or(0)
}

#[test]
fn the_watch_itself_notices_every_call() {
    let calls = memory_calls(|| drop(std::hint::black_box(vec![1u8; 100])));
    assert_eq!(calls, 2, "взял и вернул");
    assert_eq!(memory_calls(|| {}), 0);
}

/// Все состояния, в которых карта застаёт свой вызов: старт, игра, нехватка, выключенный звук,
/// пауза, новый запуск, пока старый звук ещё стихает.
fn live_through_everything(producer: &mut Producer<f32>, callback: &mut Callback, mute: &Speakers) {
    let mut output = [0.0; 16];
    let mut fill = |callback: &mut Callback| {
        let calls = memory_calls(|| callback.fill(&mut output, Duration::from_millis(5)));
        assert_eq!(calls, 0, "вызов карты трогает память");
    };
    // Больше, чем влезает: лишнее буфер не берёт.
    let mut pour = || while producer.push(0.5).is_ok() {};
    pour();
    fill(callback);
    fill(callback);
    fill(callback);
    fill(callback);
    pour();
    mute.set_muted(true);
    fill(callback);
    mute.set_muted(false);
    callback.control.set_playing(false);
    fill(callback);
    pour();
    callback.control.set_playing(true);
    fill(callback);
    fill(callback);
    let generation = callback.control.forget_sound();
    // Старый звук стихает дольше одного вызова.
    fill(callback);
    assert!(!callback.control.has_forgotten(generation));
    fill(callback);
    assert!(callback.control.has_forgotten(generation));
    pour();
    callback.control.set_playing(true);
    fill(callback);
}

/// Оба замка проигрывателя держит кто-то другой, а карта всё равно получает звук вовремя.
#[test]
fn the_card_never_touches_memory_and_never_waits_for_the_player() {
    let shared = Shared {
        session: Mutex::new(Session::new(Arc::new(timeline(Vec::new())), CANVAS)),
        changed: Condvar::new(),
    };
    let (mut producer, mut callback, speakers) = callback(2);
    // Двенадцать отсчётов: край длиннее вызова на восемь.
    speakers.set_soft_edge(SoftEdge::new(Duration::from_micros(250)));
    let control = callback.control.clone();
    let run = PlayedRun {
        start: 1,
        first_frame: 0,
        sample_rate: 48_000,
        rate: 1.0,
        frames: 0,
    };
    speakers.begin_run(run, control);
    let (done, finished) = mpsc::channel();
    std::thread::scope(|scope| {
        let session = shared.lock();
        let run = speakers.occupy();
        let speakers = &speakers;
        scope.spawn(move || {
            live_through_everything(&mut producer, &mut callback, speakers);
            done.send(()).unwrap();
        });
        let waited = finished.recv_timeout(Duration::from_secs(5));
        // Замки отпускаем раньше проверки: застрявшему потоку надо дать закончиться.
        drop((session, run));
        assert_eq!(waited, Ok(()), "вызов карты ждёт замка или упал");
    });
}
