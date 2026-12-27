//! Сколько отправок бывает в пути, когда видеокарта занята или застряла: место в очереди драйвера достаётся и соседям.
use super::{
    convoy::{Convoy, Departure, Haste, MOST_UNDERWAY, Patience, Shipper, Tidiness},
    convoys::{CROWDS, PATIENT, choir, compounds, sent, stand_together},
    montages::montage,
    pressure::{Listening, STOCK, steady, usual},
    toil::Toil,
    *,
};
use crate::timeline::{AudioEffect, Timeline};
use gpu::{Draft, Lane, LaneProgress, Purpose, Readiness};
use std::time::Instant;

/// Столько отправок бывает в пути на занятой видеокарте, сколько бы графов ни звучало: рейсы сведения и два, которые
/// держит сама нагрузка.
const MOST_IN_FLIGHT: u64 = MOST_UNDERWAY as u64 + 2;

/// Обычные сроки, но половина времени остаётся сведению: отладочная сборка медленнее настоящей.
fn in_a_debug_build() -> GraphSettings {
    let mut settings = usual();
    settings.live.waiting_share = 0.5;
    settings
}

/// Чужая отправка, которая стоит перед каждым блоком на занятой видеокарте.
const TOIL_LENGTH: Duration = Duration::from_millis(16);

/// Слушает следующую секунду монтажа, а видеокарту тем временем держит занятой отправками по `toil_length`. Кусок
/// начинают не раньше, чем через `every` после прошлого. Отвечает, сколько отправок самое большее было в пути.
fn most_in_flight(
    gpu: &Gpu,
    (toil, toil_length): (&Toil, Duration),
    listening: &mut Listening,
    montage: &Timeline,
    every: Duration,
) -> LaneProgress {
    let mut busiest = LaneProgress::default();
    let end = listening.next + 48_000;
    toil.crowd(gpu, toil_length, || {
        while listening.next < end {
            let began = Instant::now();
            listening.hear_one(montage);
            let now = gpu.progress(Lane::Sound).unwrap();
            if now.in_flight() > busiest.in_flight() {
                busiest = now;
            }
            std::thread::sleep(every.saturating_sub(began.elapsed()));
        }
    });
    busiest
}

/// Составные клипы на занятой видеокарте: рейса посреди куска дождаться уже некогда, а клипов много, и попросит его
/// каждый. В пути всё равно не больше предела, и место в очереди драйвера остаётся.
#[test]
fn compound_clips_never_pile_departures_up() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    for count in CROWDS {
        let settings = in_a_debug_build();
        let (montage, shows) =
            compounds(count, |nodes, score| on_card(&gpu, settings, nodes, score));
        let mut listening = Listening::from(0.0);
        listening.hear(&montage, 0.1);
        let load = (&toil, TOIL_LENGTH);
        let busiest = most_in_flight(&gpu, load, &mut listening, &montage, Duration::ZERO);
        assert!(
            (1..=MOST_IN_FLIGHT).contains(&busiest.in_flight()),
            "клипов {count}: {busiest:?}"
        );
        let late = shows.iter().map(|show| show.graph().report().late_blocks);
        assert!(late.sum::<u64>() > 0, "видеокарта успевала");
        assert_eq!(listening.issues, vec![], "клипов {count}");
    }
    assert_lawful(&gpu);
}

/// Видеокарта застряла, и каждый из восьми составных клипов упёрся в ответ посреди куска. Досрочный рейс на всех один:
/// остальные места в очереди остаются обычным рейсам.
#[test]
fn compound_clips_share_the_only_early_departure() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    let (montage, _) = compounds(8, |nodes, score| {
        on_card(&gpu, in_a_debug_build(), nodes, score)
    });
    let mut listening = Listening::from(0.0);
    listening.hear(&montage, 0.1);
    gpu.wait_idle(Duration::from_secs(20)).unwrap();
    let stuck = toil.occupy(&gpu, Duration::from_millis(600));
    let before = sent(&gpu);
    // Кадр составного клипа длиннее куска: на два куска приходится по одному чтению у каждого клипа.
    const PIECES: u64 = 2;
    for _ in 0..PIECES {
        listening.hear_one(&montage);
    }
    assert!(!gpu.is_finished(stuck).unwrap(), "проверка опоздала сама");
    let departures = sent(&gpu) - before;
    assert!((2..=PIECES + 1).contains(&departures), "{departures}");
    assert_lawful(&gpu);
}

/// Клипы вступают один за другим, и опаздывает каждый в своё время: на любой кусок у кого-нибудь есть свежий блок. Но
/// рейсов в пути от этого не больше.
#[test]
fn clips_that_enter_one_by_one_share_the_same_few_departures() {
    /// Длиннее срока блока: дождаться не выйдет ни разу.
    const LONG_TOIL: Duration = Duration::from_millis(60);
    const PIECE: Duration = Duration::from_millis(10);
    let gpu = card();
    let toil = Toil::new(&gpu);
    let shows = choir(
        |nodes, score| on_card(&gpu, in_a_debug_build(), nodes, score),
        32,
    );
    let clips = shows.iter().enumerate().map(|(number, show)| {
        let mut clip = steady(1 + number as u64, 0.02 * number as f64, 2.0);
        clip.height = number;
        clip.effects = vec![AudioEffect::Graph(show.clone())].into();
        clip
    });
    let montage = montage(48_000, clips.collect(), Vec::new());
    let mut listening = Listening::from(0.0);
    let busiest = most_in_flight(&gpu, (&toil, LONG_TOIL), &mut listening, &montage, PIECE);
    assert!(busiest.in_flight() <= MOST_IN_FLIGHT, "{busiest:?}");
    let late = shows.iter().map(|show| show.graph().report().late_blocks);
    assert!(late.filter(|late| *late > 0).count() > 16);
    assert_eq!(listening.issues, vec![]);
    assert_lawful(&gpu);
}

/// Видеокарта занята, а дорожек шестьдесят четыре. Ожидание и эталон все вместе берут не больше общего запаса, и очередь
/// драйвера не полнеет: в пути столько же отправок, сколько у одной дорожки. Время сравнивается с той же секундой на
/// свободной карте: сама по себе она говорила бы о занятости компьютера. Настоящую скорость меряет `sound_graph_cost`.
#[test]
fn a_busy_card_never_sees_a_queue_of_tracks() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    for count in [1, 64] {
        let settings = in_a_debug_build();
        let shows = choir(|nodes, score| on_card(&gpu, settings, nodes, score), count);
        let montage = stand_together(&shows);
        let mut listening = Listening::from(0.0);
        listening.hear(&montage, 0.1);
        listening.slowest = Duration::ZERO;
        const SOUNDED: Duration = Duration::from_secs(1);
        let spent = || -> Duration {
            let reports = shows.iter().map(|show| show.graph().report());
            reports
                .map(|report| report.waited + report.reference_time)
                .sum()
        };
        let (before, began) = (spent(), Instant::now());
        let load = (&toil, TOIL_LENGTH);
        let busiest = most_in_flight(&gpu, load, &mut listening, &montage, Duration::ZERO);
        let passed = began.elapsed();
        let spent = spent() - before;
        let live = settings.live;
        let most = live.patience * 2
            + live.catch_up_patience
            + SOUNDED.mul_f32(live.waiting_share)
            + Duration::from_millis(50);
        assert!(spent < most, "дорожек {count}: {spent:?}, можно {most:?}");
        assert!(listening.slowest < STOCK, "{:?}", listening.slowest);
        assert!(
            (1..=MOST_IN_FLIGHT).contains(&busiest.in_flight()),
            "дорожек {count}: {busiest:?}"
        );
        gpu.wait_idle(Duration::from_secs(20)).unwrap();
        let began = Instant::now();
        listening.hear(&montage, 2.1);
        let free = began.elapsed();
        assert!(
            passed < free * 2 + most,
            "дорожек {count}: {passed:?}, на свободной карте {free:?}"
        );
        assert_eq!(listening.issues, vec![]);
    }
    assert_lawful(&gpu);
}

/// Очередь драйвера полна чужой работой. Отправка не встаёт вместе с потоком звука: груз остаётся и уезжает, когда
/// место появится, в том же порядке.
#[test]
fn a_full_queue_leaves_the_load_for_the_next_time() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    let store = gpu.create_storage(Purpose::Sound, 64).unwrap();
    let (convoy, shipper) = (Convoy::default(), Shipper::default());
    let load = |haste| {
        let mut draft = Draft::default();
        draft.clear(&store);
        convoy.load(&gpu, &shipper, haste, draft)
    };
    let stuck = toil.occupy(&gpu, Duration::from_millis(400));
    while gpu.has_room(Lane::Sound).unwrap() {
        gpu.sound_computation().unwrap().submit().unwrap();
    }
    let (sounding, warming) = (load(Haste::Sounding), load(Haste::CatchingUp));
    let began = Instant::now();
    assert_eq!(convoy.depart(), Departure::NoRoom);
    assert_eq!(convoy.tidy_up(), Tidiness::CardIsBusy);
    assert!(sounding.is_loading() && warming.is_loading());
    assert!(!gpu.is_finished(stuck).unwrap(), "никто не ждал");
    assert!(began.elapsed() < Duration::from_millis(200));
    let answer = convoy.wait(&gpu, &warming, PATIENT).unwrap();
    assert_eq!(answer, Readiness::Ready);
    let mark = |voyage: &convoy::Voyage| voyage.departed().unwrap().unwrap().mark.number();
    assert_eq!(mark(&sounding) + 1, mark(&warming));
    assert_lawful(&gpu);
}

/// Видеокарта застряла. Досрочный рейс уходит один: второй ждал бы того же. Обычные уходят, пока их не наберётся предел,
/// а дальше груз ждёт на берегу и уезжает весь разом, когда видеокарта догонит.
#[test]
fn a_stuck_card_gets_only_so_many_departures() {
    let gpu = card();
    let toil = Toil::new(&gpu);
    let store = gpu.create_storage(Purpose::Sound, 64).unwrap();
    let (convoy, shipper) = (Convoy::default(), Shipper::default());
    let load = || {
        let mut draft = Draft::default();
        draft.clear(&store);
        convoy.load(&gpu, &shipper, Haste::Sounding, draft)
    };
    let stuck = toil.occupy(&gpu, Duration::from_millis(400));
    let before = sent(&gpu);
    load();
    assert_eq!(convoy.depart_early(), Departure::Left);
    let wanted = load();
    assert_eq!(convoy.depart_early(), Departure::NoRoom);
    // И тот, кому ответ нужен к сроку, лишнего рейса не отправит: дождаться его всё равно некогда.
    let hurried = Patience {
        now: Duration::from_millis(5),
        since_departure: None,
    };
    let answer = convoy.wait(&gpu, &wanted, hurried).unwrap();
    assert_eq!((answer, sent(&gpu) - before), (Readiness::Late, 1));
    for _ in 1..MOST_UNDERWAY {
        assert_eq!(convoy.depart(), Departure::Left);
        load();
    }
    let last = load();
    assert_eq!(convoy.depart(), Departure::NoRoom);
    assert_eq!(sent(&gpu) - before, MOST_UNDERWAY as u64);
    assert!(!gpu.is_finished(stuck).unwrap(), "никто не ждал");
    assert_eq!(convoy.wait(&gpu, &last, PATIENT), Ok(Readiness::Ready));
    assert_eq!(sent(&gpu) - before, MOST_UNDERWAY as u64 + 1);
    assert_lawful(&gpu);
}
