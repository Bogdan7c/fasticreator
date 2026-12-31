//! Помощник кеша в проверках окна: сам он подставной, а службы, которые его зовут, живут в своих потоках, и окно их ждёт.
use super::editing_tests::Window;
use crate::cache_making::{CacheEvent, CacheTask, Stop};
use std::time::{Duration, Instant};

/// Дольше этого ничего не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(20);

/// Ждёт того, что делает не окно.
pub(super) fn until(window: &mut Window, what: &str, is_so: impl Fn(&mut Window) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_so(window) {
        assert!(Instant::now() < deadline, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(1));
        window.harness.step();
    }
    window.settle();
}

/// Проходит время, за которое правки успевают стихнуть, и каждый, кому пора за дело, за него берётся.
pub(super) fn calm(window: &mut Window) {
    let settings = window.app().workspace().settings().render_cache;
    let pause = settings.start_after().as_secs_f64();
    let now = |window: &Window| window.harness.ctx.input(|input| input.time);
    let start = now(window);
    while now(window) <= start + pause {
        window.harness.step();
    }
    until(window, "планов", |window| {
        let known = window.app().engine_ports.ahead();
        known.proxies.settled().is_some()
            && known.footage.settled().is_some()
            && known.frames.settled().is_some()
    });
    // Часы здесь свои, и спящая служба о них не знает.
    window.app().engine_ports.attention().stir();
    // Чего быть не должно, тому дают время случиться.
    std::thread::sleep(Duration::from_millis(30));
    window.settle();
}

/// Ждёт, пока помощник возьмётся за такое дело.
pub(super) fn working<Found>(
    window: &mut Window,
    what: &str,
    is_so: impl Fn(&CacheTask) -> Option<Found>,
) -> Found {
    let deadline = Instant::now() + PATIENCE;
    loop {
        {
            let maker = window.app().fake_cache_maker.state();
            let last = maker.started.last().filter(|_| maker.is_busy);
            if let Some(found) = last.and_then(&is_so) {
                return found;
            }
            assert!(
                Instant::now() < deadline,
                "не дождались: {what}, а помощник делает {last:?}"
            );
        }
        std::thread::sleep(Duration::from_millis(1));
        window.harness.step();
    }
}

/// Говорит за помощника, чем кончилось дело, которое он сейчас делает.
pub(super) fn ends(window: &mut Window, outcome: Result<(), Stop>) {
    working(window, "дела помощнику", |_| Some(()));
    window.app().fake_cache_maker.state().events = vec![CacheEvent::Ended(outcome)];
    until(window, "помощник услышан", |window| {
        window.app().fake_cache_maker.state().events.is_empty()
    });
}

/// То же о доле.
pub(super) fn does(window: &mut Window, share: f32) {
    window.app().fake_cache_maker.state().events = vec![CacheEvent::Progress(share)];
    until(window, "доля услышана", |window| {
        window.app().fake_cache_maker.state().events.is_empty()
    });
}
