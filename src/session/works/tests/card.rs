//! Кому и когда достаётся видеокарта.
use super::*;

/// Окно, в котором ничего не происходит уже минуту.
fn still() -> attention::Sight {
    attention::Sight {
        at: Duration::from_secs(60),
        version: 1,
        is_in_hand: false,
        is_playing: false,
        awaits_frame: false,
        looked_at: Default::default(),
    }
}

/// Тяжёлая работа стоит на паузе, пока идёт показ, и встаёт со своей рукой: будят её сразу, как только показ кончился, а не когда выйдет
/// срок. Отменить её можно и во сне.
#[test]
fn a_heavy_work_sleeps_until_the_card_is_free() {
    let mut watched = None;
    let bench = Bench::with(|tools| {
        let desk = ExportDesk::new(Box::new(FakeRunner::default()), 1);
        // Словам окна верят дольше, чем длится проверка: проснуться по сроку здесь нельзя.
        tools.attention = attention::Attention::trusting(desk, PATIENCE * 10);
        watched = Some(tools.attention.clone());
    });
    let attention = watched.unwrap();
    let playing = || attention::Sight {
        is_playing: true,
        ..still()
    };
    attention.watch(playing());
    let drawing = bench.orders(bench.owner, "frame.prepare", json!({}));
    let is_paused = |state: &JobState| *state == JobState::Paused;
    bench.wait(drawing, "паузы", is_paused);
    attention.watch(still());
    bench.draws.wait_for_work();
    let state = bench.job(drawing).state;
    assert!(is_running(&state), "пауза кончилась: {state:?}");
    bench.draws.open();
    assert!(matches!(bench.ended(drawing), JobState::Done { .. }));

    attention.watch(attention::Sight {
        is_in_hand: true,
        ..still()
    });
    let drawing = bench.orders(bench.owner, "frame.prepare", json!({}));
    bench.wait(drawing, "паузы", is_paused);
    let session = bench.host.session();
    session.cancel_job(bench.owner, drawing).unwrap();
    assert_eq!(bench.ended(drawing), JobState::Cancelled);

    // Пока работа спала, вход стал другим: проснувшись, она уходит, а не рисует прежнее.
    attention.watch(playing());
    let drawing = bench.orders(bench.owner, "frame.prepare", json!({}));
    bench.wait(drawing, "паузы", is_paused);
    bench.turns_down();
    attention.watch(still());
    assert_eq!(bench.ended(drawing), JobState::Outdated);
    assert_eq!(
        bench.drawn.load(Ordering::SeqCst),
        1,
        "рисовала лишь первая"
    );
}

/// Работа впрок уступает очередь той, которую заказали позже, но ждут.
#[test]
fn what_is_waited_for_goes_before_work_ahead() {
    let bench = Bench::new();
    let session = bench.host.session();
    let busy = bench.orders(bench.owner, "sound.listen", json!({}));
    bench.wait(busy, "начала", is_running);
    let ahead = bench.orders(bench.owner, "frame.prepare", json!({}));
    let awaited = bench.orders(bench.owner, "sound.ignore", json!({}));
    session.cancel_job(bench.owner, busy).unwrap();
    bench.ignores.wait_for_work();
    let state = bench.job(ahead).state;
    assert!(matches!(state, JobState::Queued { .. }), "{state:?}");
    bench.ignores.open();
    assert!(matches!(bench.ended(awaited), JobState::Done { .. }));
    bench.draws.open();
    assert!(matches!(bench.ended(ahead), JobState::Done { .. }));
}
