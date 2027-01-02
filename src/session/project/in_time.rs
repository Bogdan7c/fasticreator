//! Дела, которые могут зависнуть вместе с диском. Делает их отдельный поток, и ждут его не дольше срока.
use crate::terminal::say;
use std::{
    sync::mpsc::{RecvTimeoutError, SendError, sync_channel},
    time::{Duration, Instant},
};

/// Как часто смотреть, закончилось ли начатое.
pub const LOOKS_EVERY: Duration = Duration::from_millis(5);

/// Делает дело в стороне и ждёт его, пока не пора. `None` — не дождались: зависший диск не должен унести с собой и остальное.
pub fn in_time<Done: Send + 'static>(
    is_over: &dyn Fn() -> bool,
    work: impl FnOnce() -> Done + Send + 'static,
) -> Option<Done> {
    in_time_or(is_over, work, drop)
}

/// То же, а сделанное, которого не дождались, достаётся `late`: зовут его в том же потоке, когда диск наконец ответит.
pub fn in_time_or<Done: Send + 'static>(
    is_over: &dyn Fn() -> bool,
    work: impl FnOnce() -> Done + Send + 'static,
    late: impl FnOnce(Done) + Send + 'static,
) -> Option<Done> {
    // Отдают из рук в руки. В очереди на одно место сделанное могло бы остаться навсегда: тот, кто ждал, уже ушёл, а тот, кто делал, об этом не узнал.
    let (tell, told) = sync_channel(0);
    #[cfg(test)]
    let errand = document::disk::watched::errand();
    let working = std::thread::Builder::new()
        .name("disk-in-time".to_owned())
        .spawn(move || {
            #[cfg(test)]
            document::disk::watched::belongs_to(errand);
            if let Err(SendError(done)) = tell.send(work()) {
                late(done);
            }
        });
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
    within_or(patience, work, drop)
}

/// То же, а опоздавшее достаётся `late`.
pub fn within_or<Done: Send + 'static>(
    patience: &dyn Fn() -> Duration,
    work: impl FnOnce() -> Done + Send + 'static,
    late: impl FnOnce(Done) + Send + 'static,
) -> Option<Done> {
    let began = Instant::now();
    in_time_or(&|| began.elapsed() >= patience(), work, late)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    const PATIENCE: Duration = Duration::from_secs(60);

    /// Сделанное достаётся ровно одному: тому, кто дождался, или тому, кто разбирает опоздавшее. Ни разу не обоим и не никому.
    #[test]
    fn what_is_done_goes_to_exactly_one() {
        for moment in 0..200 {
            let (tell, told) = channel();
            let (tell_late, late) = (tell.clone(), tell);
            let began = Instant::now();
            let waits = Duration::from_micros(moment * 50);
            let done = in_time_or(
                &|| began.elapsed() >= waits,
                move || std::thread::sleep(Duration::from_millis(5)),
                move |()| tell_late.send(()).unwrap(),
            );
            drop(late);
            assert_eq!(
                done.is_none(),
                told.recv_timeout(PATIENCE).is_ok(),
                "{moment}"
            );
        }
    }
}
