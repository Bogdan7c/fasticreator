//! Сколько памяти держит съёмка, что бывает, когда её мало, и что остаётся после падения её потока.
use super::*;

const FRAME: u64 = 64 * 36 * 4;

/// Кадр ждёт и наготове, и на чтение — а занимает место один раз: поток съёмки не отстаёт, и отказывать не в чем. Происшествие здесь
/// настоящее: о выдуманном рекордер ответил бы, что его нет, стоило карте прочитать снимки раньше последней проверки.
#[test]
fn a_frame_that_waits_twice_is_counted_once() {
    let mut bench = Bench::new(settings(|own| {
        own.captures.enabled = true;
        own.captures.before_frames = 4;
        own.captures.after_frames = 4;
        // Наготове помещаются все, а сосчитанные дважды — уже нет.
        own.captures.memory_bytes = 1 << 20;
        own.captures.longest_side = 64;
    }));
    let shared = bench.captures().0.unwrap();
    let most = (1 << 20) / FRAME;
    (0..most * 2 / 3).for_each(|_| bench.show());
    let (ready, bytes) = locked(&shared.desk).waiting();
    assert_eq!(bytes, ready as u64 * FRAME);
    let only_now = Window {
        before: Duration::ZERO,
        after: Duration::ZERO,
    };
    let kept = shared.flight.upgrade().unwrap().pin(only_now).unwrap();
    // Поток съёмки стоит, пока стол держат: все «до» ждут чтения, оставаясь и наготове.
    let mut desk = locked(&shared.desk);
    let now = shared.journal.now();
    desk.begin(kept, now, now, &CaptureWish::default());
    assert_eq!(desk.errands.len(), 4);
    assert_eq!(desk.waiting().1, bytes);
    drop(desk);
    (0..4).for_each(|_| bench.show());
    assert_eq!(bench.captured(kept).len(), 8, "четыре до и четыре после");
    assert_eq!(bench.captures().status().last_refusal, None);
}

/// Снимки, которые держит кто-то ещё — плеер в запасе или экран, — занимают то же место, и наготове остаётся меньше.
#[test]
fn frames_held_by_the_player_take_the_same_room() {
    let room = 8 * FRAME;
    let mut bench = Bench::new(settings(|own| {
        own.captures.enabled = true;
        own.captures.before_frames = 100;
        own.captures.memory_bytes = 1 << 20;
        own.captures.longest_side = 64;
    }));
    let order = bench.captures().order().unwrap();
    order.room.allow(room);
    let held: Vec<_> = (0..3).map(|_| bench.draw(Some(order.clone()))).collect();
    assert_eq!(bench.captures().status().card_bytes, 3 * FRAME);
    for _ in 0..20 {
        bench.show();
        assert!(order.room.used() <= room);
    }
    let status = bench.captures().status();
    // Из восьми мест три у плеера и два свободны для следующих кадров.
    assert_eq!((status.ready_frames, status.refused), (3, 0));
    drop(held);
    assert_eq!(bench.captures().status().card_bytes, 3 * FRAME);
}

/// Прежние снимки ещё не прочитаны, и новому нет места: виновата скорость, а не предел, и сказано именно это.
#[test]
fn a_backlog_is_told_from_a_small_limit() {
    let mut bench = Bench::new(settings(|own| own.captures.longest_side = 64));
    let shared = bench.captures().0.unwrap();
    bench.captures().ask(&CaptureWish::default()).unwrap();
    let order = bench.captures().order().unwrap();
    // Кадр больше всего предела, а ждать некого: дело в пределе.
    order.room.allow(FRAME - 1);
    let refused = bench.draw(Some(order.clone()));
    let shows = Shows::New(refused);
    let now = shared.journal.now();
    locked(&shared.desk).window_shows(shows, Screen::Moves, now);
    let told = bench.captures().status().last_refusal;
    assert_eq!(told, Some(Refusal::NoRoom));
    locked(&shared.desk).last_refusal = None;
    order.room.allow(FRAME);
    let first = bench.draw(Some(order.clone()));
    let second = bench.draw(Some(order));
    let mut desk = locked(&shared.desk);
    let now = shared.journal.now();
    desk.window_shows(Shows::New(first), Screen::Moves, now);
    assert_eq!(desk.last_refusal, None);
    desk.window_shows(Shows::New(second), Screen::Moves, now);
    assert_eq!(desk.last_refusal, Some(Refusal::Behind));
}

/// Поток съёмки упал. Начатое брошено и посчитано, окно не пишет вечно «снимаю», а следующая съёмка идёт как обычно.
#[test]
fn a_crash_of_the_capturing_thread_ends_only_what_was_begun() {
    let mut bench = Bench::new(settings(|own| {
        own.captures.wait = Duration::from_secs(60);
    }));
    let shared = bench.captures().0.unwrap();
    locked(&shared.desk).errands.push_back(Errand::Crash);
    bench.captures().ask(&CaptureWish::default()).unwrap();
    assert!(bench.captures().wait_until_done(PATIENCE), "съёмка зависла");
    let status = bench.captures().status();
    assert_eq!(
        (status.taking, status.last_refusal),
        (0, Some(Refusal::Crashed))
    );
    let first = bench.next;
    let asked = bench.captures().ask(&CaptureWish::default()).unwrap();
    (0..3).for_each(|_| bench.show());
    assert_eq!(bench.frames(asked)[0], f64::from(first));
}
