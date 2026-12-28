//! Дела, которые могут зависнуть вместе с диском. Делает их отдельный поток, и ждут его не дольше срока.
use crate::terminal::say;
use std::{
    sync::mpsc::{RecvTimeoutError, sync_channel},
    time::{Duration, Instant},
};

/// Как часто смотреть, закончилось ли начатое.
pub const LOOKS_EVERY: Duration = Duration::from_millis(5);

/// Делает дело в стороне и ждёт его, пока не пора. `None` — не дождались: зависший диск не должен унести с собой и остальное.
pub fn in_time<Done: Send + 'static>(
    is_over: &dyn Fn() -> bool,
    work: impl FnOnce() -> Done + Send + 'static,
) -> Option<Done> {
    let (tell, told) = sync_channel(1);
    let working = std::thread::Builder::new()
        .name("disk-in-time".to_owned())
        // Не дождались — и рассказывать некому.
        .spawn(move || drop(tell.send(work())));
    if let Err(error) = working {
        say(format_args!("The disk was not asked: {error}"));
    }
    loop {
        match told.recv_timeout(LOOKS_EVERY) {
            Ok(done) => return Some(done),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) if is_over() => return None,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// То же, а срок считают с этого мига. Пока ждут, терпения может стать и меньше: поэтому о нём спрашивают каждый раз заново.
pub fn within<Done: Send + 'static>(
    patience: &dyn Fn() -> Duration,
    work: impl FnOnce() -> Done + Send + 'static,
) -> Option<Done> {
    let began = Instant::now();
    in_time(&|| began.elapsed() >= patience(), work)
}
