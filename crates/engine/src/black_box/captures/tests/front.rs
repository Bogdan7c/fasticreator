//! Показ не ждёт съёмки: пока никого не снимают, кадр окна не берёт ни одного замка, а во время съёмки не ждёт тяжёлого.
use super::*;
use std::sync::mpsc;

/// Окно на каждом кадре спрашивает заказ, спрашивает, снимают ли, и говорит, что показало. Замки при этом считают, а не время: на свободной
/// машине любой из них берётся сразу.
#[test]
fn a_frame_nobody_captures_takes_no_lock() {
    let mut bench = Bench::new(settings(|_| {}));
    let captures = bench.captures();
    let before = captures.locks_taken();
    for screen in [Screen::Moves, Screen::Stands, Screen::Blank] {
        bench.show();
        assert!(!captures.is_taking());
        captures.window_shows(Shows::TheSame, screen);
    }
    assert_eq!(captures.locks_taken(), before);
    // Счётчик не молчит: во время съёмки окно говорит со столом.
    captures.window_shows(Shows::TheSame, Screen::Moves);
    let asked = captures.ask(&CaptureWish::default()).unwrap();
    assert!(captures.is_taking());
    let before = captures.locks_taken();
    (0..3).for_each(|_| bench.show());
    assert!(captures.locks_taken() > before);
    assert_eq!(bench.frames(asked), [3.0, 4.0, 5.0]);
    assert!(!captures.is_taking());
}

/// Лента звука — мегабайты. Пока её заводят, окно в своём потоке берёт заказ и показывает кадр: стол свободен.
#[test]
fn the_window_shows_frames_while_the_tape_is_made() {
    let bench = Bench::new(settings(|own| {
        own.captures.points = BTreeSet::from([CapturePoint::Frame, CapturePoint::Sound]);
    }));
    let captures = bench.captures();
    let shared = captures.0.clone().unwrap();
    let window = captures.clone();
    let (tell, told) = mpsc::channel();
    *shared.while_making.lock() = Some(Box::new(move || {
        let (answer, answered) = mpsc::channel();
        thread::spawn(move || {
            let had_order = window.order().is_some();
            window.window_shows(Shows::TheSame, Screen::Moves);
            answer.send(had_order)
        });
        // Стоит стол — не ответит никто, и проверка кончится сроком.
        tell.send(answered.recv_timeout(PATIENCE)).unwrap();
    }));
    captures.ask(&CaptureWish::default()).unwrap();
    // Заказ выходит вместе с лентой: вышел бы раньше — стоящий кадр перерисовали бы дважды.
    assert_eq!(told.recv().unwrap(), Ok(false), "окно ждало ленту");
    let order = captures.order().expect("заказ есть");
    assert!(order.takes_still() && order.sound.is_some());
}

/// Стол только решает, что стало лишним. Освобождают снимки и ленту те, кто его спросил, когда замок уже отпущен.
#[test]
fn the_desk_hands_over_what_is_to_be_freed() {
    let mut bench = Bench::new(settings(|own| {
        own.captures.enabled = true;
        own.captures.points = BTreeSet::from([CapturePoint::Frame, CapturePoint::Sound]);
    }));
    (0..2).for_each(|_| bench.show());
    let shared = bench.captures().0.unwrap();
    let room = bench.captures().order().unwrap().room.clone();
    let mut desk = shared.desk.lock();
    let before = room.used();
    desk.apply(RecorderSettings::default().captures);
    assert_eq!(room.used(), before, "освободили под замком");
    let spent = desk.take_spent();
    let former = shared.front.publish(&desk);
    drop(desk);
    drop((spent, former));
    assert_eq!(room.used(), 0);
}
