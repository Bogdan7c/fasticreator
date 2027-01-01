//! Сессию закрывают в тот самый миг, когда чёрный ящик берёт её проект.
use super::*;
use crate::ports::tests::host_by;
use document::{editor::DocumentOrigin, project_file::Variants};
use kernel::{Clock, Host, Now, Opened, SystemClock};
use recorder::FlightRecorder;
use std::sync::{
    Arc, Mutex, Weak,
    mpsc::{self, Sender},
};

/// Часы сессии. Их спрашивает всякий, кто на неё смотрит, — и как раз в этот миг её отпускает владелец: последней остаётся ссылка
/// смотрящего. А уходя вместе с сессией, они обращаются к рекордеру, как вправе любая её часть.
struct ClosingClock {
    clock: SystemClock,
    /// `None` — владелец ещё не собрался уходить или уже ушёл.
    owner: Mutex<Option<Host>>,
    flight: Weak<FlightRecorder>,
    gone: Sender<()>,
}

impl Clock for ClosingClock {
    fn now(&self) -> Now {
        let owner = self.owner.lock().unwrap().take();
        drop(owner);
        self.clock.now()
    }
}

impl Drop for ClosingClock {
    fn drop(&mut self) {
        // Эта просьба ждёт замка рекордера: занят он этим же потоком — поток встал навсегда.
        self.flight.upgrade().unwrap().collect_now();
        self.gone.send(()).unwrap();
    }
}

#[test]
fn a_session_closed_in_the_moment_of_a_trouble_stops_nobody() {
    let journal = Recorder::new(settings().rings()).unwrap();
    let writer = journal.writer(&WRITER).unwrap();
    let black_box = BlackBox::on(journal, settings());
    let (gone, is_gone) = mpsc::channel();
    let clock = Arc::new(ClosingClock {
        clock: SystemClock::started_now(),
        owner: Mutex::default(),
        flight: Arc::downgrade(&black_box.live.as_ref().unwrap().flight),
        gone,
    });
    let opened = Opened {
        document: document::model::project::Project::new(Default::default()),
        origin: DocumentOrigin::New,
        variants: Variants::NONE,
        untied: Vec::new(),
    };
    let host = host_by(clock.clone(), opened);
    black_box.watch_project(&host);
    let session = host.weak();
    *clock.owner.lock().unwrap() = Some(host);
    drop(clock);

    let mut event = writer.event(&media_engine::journal::FAILED);
    event.value(Value::code(6)).send();
    if is_gone.recv_timeout(PATIENCE).is_err() {
        // Вставший поток рекордера не дождаться и при уборке: пусть проверка упадёт, а не повиснет.
        std::mem::forget(black_box);
        panic!("сессию отпустили под замком рекордера, и поток встал");
    }
    assert!(session.upgrade().is_none(), "сессии больше нет");
    let fragments = black_box.status().unwrap().fragments;
    let [incident] = &fragments[..] else {
        panic!("{fragments:?}");
    };
    let case = black_box.papers.of(incident.id).unwrap();
    assert!(case.past.is_some(), "проект того мига взяли");
}
