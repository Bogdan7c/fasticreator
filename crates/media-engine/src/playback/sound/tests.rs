//! Звук без звуковой карты: её вызов зовут руками, а целый поток звука играет на подставной.
use super::{
    callback::{Callback, CardControl},
    intake::Intake,
    *,
};
use crate::test_support::{audio_clip, media, seconds, timeline};
use rtrb::{Producer, RingBuffer};
use stand::{NO_CARD, RATE, StandCard, player_on, ramp_montage, wait_for};

mod graph;
mod guard;
mod hauling;
mod lock_free;
mod restart;

/// Вызов карты, который уже играет, и писатель его буфера. Край резкий: видно каждый отсчёт.
fn callback(device_channels: usize) -> (Producer<f32>, Callback, Speakers) {
    let (producer, consumer) = RingBuffer::new(64);
    let speakers = Speakers::default();
    speakers.set_soft_edge(SoftEdge::NONE);
    let control = Arc::new(CardControl::new());
    control.set_playing(true);
    let intake = Intake::new(consumer, speakers.dial());
    let callback = Callback::new(control, intake, speakers.dial(), 48_000, device_channels);
    (producer, callback, speakers)
}

#[test]
fn card_gets_sound_then_silence_and_forgets_it_on_a_new_start() {
    let (mut producer, mut callback, _speakers) = callback(2);
    for sample in [0.1, 0.2, 0.3, 0.4] {
        producer.push(sample).unwrap();
    }
    let mut output = [9.0; 6];
    callback.fill(&mut output, Duration::ZERO);
    assert_eq!(output, [0.1, 0.2, 0.3, 0.4, 0.0, 0.0]);
    assert_eq!(callback.played(), 2);

    producer.push(0.7).unwrap();
    producer.push(0.7).unwrap();
    let generation = callback.control.forget_sound();
    callback.control.set_playing(true);
    callback.fill(&mut output, Duration::ZERO);
    assert_eq!(output, [0.0; 6]);
    assert!(callback.control.has_forgotten(generation));
}

#[test]
fn muted_card_is_silent_but_time_goes_on() {
    let (mut producer, mut callback, speakers) = callback(2);
    speakers.set_muted(true);
    producer.push(0.5).unwrap();
    producer.push(0.6).unwrap();
    let mut output = [9.0; 2];
    callback.fill(&mut output, Duration::ZERO);
    assert_eq!(output, [0.0; 2]);
    assert_eq!(callback.played(), 1);
}

#[test]
fn surround_and_mono_cards_get_both_channels() {
    let (mut producer, mut callback, _speakers) = callback(4);
    producer.push(0.2).unwrap();
    producer.push(0.6).unwrap();
    let mut output = [0.0; 4];
    callback.fill(&mut output, Duration::ZERO);
    assert_eq!(output, [0.2, 0.6, 0.0, 0.0]);
    let (mut producer, mut callback, _speakers) = self::callback(1);
    producer.push(0.2).unwrap();
    producer.push(0.6).unwrap();
    let mut output = [0.0; 1];
    callback.fill(&mut output, Duration::ZERO);
    assert!((output[0] - 0.4).abs() < 1e-6);
}

/// Нехватка считается, когда карта просит больше готового, и только пока она играет.
#[test]
fn missing_sound_is_counted_only_while_the_card_plays() {
    let (mut producer, mut callback, speakers) = callback(2);
    let mut output = [0.0; 8];
    let counted = || {
        let report = speakers.report();
        (report.shortages, report.missing_frames)
    };
    (0..8).for_each(|_| producer.push(0.5).unwrap());
    callback.fill(&mut output, Duration::ZERO);
    assert_eq!(counted(), (0, 0), "звука хватило ровно");
    producer.push(0.5).unwrap();
    producer.push(0.5).unwrap();
    callback.fill(&mut output, Duration::ZERO);
    assert_eq!(counted(), (1, 3));
    callback.fill(&mut output, Duration::ZERO);
    assert_eq!(counted(), (2, 7));
    callback.control.set_playing(false);
    callback.fill(&mut output, Duration::ZERO);
    assert_eq!(counted(), (2, 7), "на паузе звука и не ждут");
}

/// Отсчёты прошлого запуска новому не приписываются, даже пока карта про него ещё не знает.
#[test]
fn played_samples_belong_to_their_own_run() {
    let (mut producer, mut callback, speakers) = callback(2);
    let run = |start, first_frame| PlayedRun {
        start,
        first_frame,
        sample_rate: RATE,
        rate: 1.0,
        frames: 0,
    };
    let control = callback.control.clone();
    speakers.begin_run(run(1, 500), control.clone());
    (0..8).for_each(|_| producer.push(0.5).unwrap());
    let mut output = [0.0; 6];
    callback.fill(&mut output, Duration::ZERO);
    let played = speakers.report().run.unwrap();
    assert_eq!((played.frames, played.place()), (3, 503));

    control.forget_sound();
    speakers.begin_run(run(2, 9000), control);
    assert_eq!(speakers.report().run, None, "карта ещё на старом запуске");
    callback.fill(&mut output, Duration::ZERO);
    assert_eq!(speakers.report().run, Some(run(2, 9000)));
    speakers.end_run();
    assert_eq!(speakers.report().run, None);
}

/// Номер отсчёта снаружи — тот самый отсчёт, который карта сыграла последним.
#[test]
fn the_player_names_the_exact_sample_the_card_has_reached() {
    let card = StandCard::default();
    let player = player_on(&card, ramp_montage());
    let mut starts = Vec::new();
    for from in [1.0, 3.5] {
        let silent = card.played().len();
        player.seek(seconds(from));
        player.play(1.0);
        let first_frame = (from * f64::from(RATE)) as i64;
        let run = wait_for(|| {
            let run = player.card_report().run;
            run.filter(|run| run.first_frame == first_frame && run.frames > 9_600)
        });
        assert_eq!((run.sample_rate, run.rate), (RATE, 1.0));
        starts.push(run.start);
        let sounding = wait_for(|| {
            let played = card.played().split_off(silent);
            let begins = played.iter().position(|sample| *sample > 0.0)?;
            let sounding = played[begins..].to_vec();
            (sounding.len() >= run.frames as usize).then_some(sounding)
        });
        // Значение отсчёта называет его место: чужой или пропущенный отсчёт виден сразу.
        let last = sounding[run.frames as usize - 1];
        let named = (run.place() - 1) as f64 / f64::from(RATE) / 10.0;
        assert!((f64::from(last) - named).abs() < 1e-6, "{last} и {named}");
        player.pause();
        wait_for(|| card.played().ends_with(&[0.0; 512]).then_some(()));
    }
    assert!(starts[0] < starts[1]);
}

/// Беды, после которых звук идёт дальше, карту не ломают: их только считают.
#[test]
fn harmless_troubles_are_counted_and_do_not_reopen_the_card() {
    let card = StandCard::default();
    let player = player_on(&card, ramp_montage());
    player.play(1.0);
    let reached = |frames| {
        let run = player.card_report().run;
        run.filter(|run| run.frames > frames).map(|run| run.start)
    };
    let start = wait_for(|| reached(2_000));
    // Индикатор показывает то, что слышно: первые секунды подъёма тихие, но не немые.
    wait_for(|| (player.poll().levels.output[0] > 0.0).then_some(()));
    for kind in [
        cpal::ErrorKind::Xrun,
        cpal::ErrorKind::Xrun,
        cpal::ErrorKind::DeviceChanged,
        cpal::ErrorKind::RealtimeDenied,
    ] {
        card.complain(kind);
    }
    let report = wait_for(|| {
        let report = player.card_report();
        report.is_realtime_denied.then_some(report)
    });
    assert_eq!((report.xruns, report.reroutes), (2, 1));
    assert_eq!(wait_for(|| reached(9_000)), start, "игра не прерывалась");
    assert_eq!(player.poll().device_error, None);
    // И следующий запуск идёт на той же карте.
    player.seek(seconds(2.0));
    wait_for(|| reached(2_000).filter(|next| *next > start));
    assert_eq!(card.times_opened(), 1);
}

/// Карту вынули посреди игры и вставили обратно. Человек узнаёт сразу, картинка идёт дальше, а
/// звук возвращается сам и с того места, которое сейчас на экране.
#[test]
fn an_unplugged_card_is_named_at_once_and_comes_back_by_itself() {
    let card = StandCard::default();
    let player = player_on(&card, ramp_montage());
    player.seek(seconds(1.0));
    player.play(1.0);
    let sounding = |more_than: u64| {
        let run = player.card_report().run;
        run.filter(|run| run.frames > more_than)
    };
    let before = wait_for(|| sounding(5_000));

    card.unplug();
    let unplugged_at = Instant::now();
    let reason = wait_for(|| player.poll().device_error);
    assert!(unplugged_at.elapsed() < Duration::from_millis(500));
    assert!(reason.contains("not available"), "{reason}");
    assert_eq!(player.card_report().run, None, "сыграть нечем");
    let (silent_from, lost_at) = (player.position(), Instant::now());
    std::thread::sleep(Duration::from_millis(300));
    let status = player.poll();
    assert_eq!(status.phase, PlaybackPhase::Playing);
    let (moved, passed) = (status.position, lost_at.elapsed().as_secs_f64());
    let moved = moved.saturating_sub(silent_from).as_secs_f64();
    assert!(
        (moved - passed).abs() < 0.05,
        "за {passed} с ушли на {moved}"
    );
    assert!(card.times_opened() <= 3, "карту дёргают слишком часто");

    let heard_before = card.played().len();
    card.plug_back();
    let run = wait_for(|| sounding(2_000));
    assert!(run.start > before.start);
    assert_eq!(player.card_report().returns, 1);
    // Звук встал туда, где картинка: значение отсчёта называет его место.
    let (place, position) = (run.place() as f64 / f64::from(RATE), player.position());
    assert!((place - position.as_secs_f64()).abs() < 0.3, "{place}");
    let heard = card.played().split_off(heard_before);
    let last = f64::from(*heard.last().unwrap()) * 10.0;
    assert!((last - place).abs() < 0.3, "{last} и {place}");
    wait_for(|| player.poll().device_error.is_none().then_some(()));
}

/// Устройство пропало, а другое уже есть: звук возвращается без паузы, но жалобу успевает увидеть
/// и тот, кто спрашивает раз в кадр.
#[test]
fn a_lost_device_with_a_replacement_is_heard_again_right_away() {
    let card = StandCard::default();
    let player = player_on(&card, ramp_montage());
    player.play(1.0);
    let frames = || player.card_report().run.map(|run| (run.start, run.frames));
    let (first, _) = wait_for(|| frames().filter(|(_, frames)| *frames > 50_000));
    card.complain(cpal::ErrorKind::DeviceNotAvailable);
    let lost_at = Instant::now();
    let mut complaints = 0;
    wait_for(|| {
        std::thread::sleep(Duration::from_millis(16));
        complaints += usize::from(player.poll().device_error.is_some());
        frames().filter(|(start, frames)| *start > first && *frames > 4_800)
    });
    assert!(
        lost_at.elapsed() < REOPEN_INTERVAL,
        "первая попытка не ждёт"
    );
    assert!(complaints > 0, "человек ничего не узнал");
    assert_eq!(card.times_opened(), 2);
}

/// Карта умерла на паузе, а при пуске нашлась новая: жаловаться не на что.
#[test]
fn a_card_lost_on_pause_is_replaced_without_a_complaint() {
    let card = StandCard::default();
    let player = player_on(&card, ramp_montage());
    let sounding = |start: u64| {
        let run = player.card_report().run;
        run.filter(|run| run.start > start && run.frames > 2_000)
    };
    player.play(1.0);
    let first = wait_for(|| sounding(0)).start;
    player.pause();
    wait_for(|| card.played().ends_with(&[0.0; 512]).then_some(()));
    card.complain(cpal::ErrorKind::DeviceNotAvailable);
    wait_for(|| card.has_said_everything().then_some(()));
    player.play(1.0);
    wait_for(|| {
        assert_eq!(player.poll().device_error, None);
        sounding(first)
    });
    assert_eq!(card.times_opened(), 2);
}

/// Карты не было с самого начала: игра идёт молча, а звук приходит вместе с картой.
#[test]
fn a_card_that_appears_during_playback_starts_to_sound() {
    let card = StandCard::default();
    card.take_away();
    let player = player_on(&card, ramp_montage());
    player.play(1.0);
    let status = wait_for(|| {
        let status = player.poll();
        (status.phase == PlaybackPhase::Playing).then_some(status)
    });
    let reason = status.device_error.unwrap();
    assert!(reason.ends_with(NO_CARD), "{reason}");
    card.plug_back();
    wait_for(|| player.card_report().run.filter(|run| run.frames > 2_000));
    assert_eq!(player.card_report().returns, 1);
}

/// Карта зависла посреди игры и ни на что не пожаловалась. Человек узнаёт и об этом, картинка не
/// сбивается, а звук возвращается на карте, открытой заново.
#[test]
fn a_card_that_falls_silent_without_an_error_is_named_and_replaced() {
    let card = StandCard::default();
    let player = player_on(&card, ramp_montage());
    player.play(1.0);
    let sounding = |start: u64| {
        let run = player.card_report().run;
        run.filter(|run| run.start > start && run.frames > 2_000)
    };
    let first = wait_for(|| sounding(0)).start;

    card.freeze();
    let (frozen_at, frozen_place) = (Instant::now(), player.position());
    let reason = wait_for(|| player.poll().device_error);
    let silent_for = frozen_at.elapsed().as_secs_f64();
    assert_eq!(reason, NO_ANSWER);
    let heard_before = card.played().len();
    let run = wait_for(|| sounding(first));
    // Пока карта молчала, картинка шла вместе с настоящим временем, и новый запуск начат с неё.
    let resumed = run.first_frame as f64 / f64::from(RATE);
    let moved = resumed - frozen_place.as_secs_f64();
    assert!(
        (moved - silent_for).abs() < 0.5,
        "за {silent_for} с ушли на {moved}"
    );
    // Значение отсчёта называет его место: звучит то, что и должно.
    let heard = card.played().split_off(heard_before);
    let last = f64::from(*heard.last().unwrap()) * 10.0;
    let place = run.place() as f64 / f64::from(RATE);
    assert!((last - place).abs() < 0.3, "{last} и {place}");
    assert_eq!((player.card_report().returns, card.times_opened()), (1, 2));
    wait_for(|| player.poll().device_error.is_none().then_some(()));
}

/// Карта открывается, но звука не просит. Картинка из-за неё не замирает: идёт молча. То же, если
/// о своей беде карта ничего не сказала.
#[test]
fn a_card_that_opens_but_stays_deaf_does_not_stop_the_picture() {
    for trouble in [Some(cpal::ErrorKind::DeviceNotAvailable), None] {
        let card = StandCard::default();
        let player = player_on(&card, ramp_montage());
        player.play(1.0);
        wait_for(|| player.card_report().run.filter(|run| run.frames > 2_000));
        card.go_deaf();
        if let Some(kind) = trouble {
            card.complain(kind);
        }
        wait_for(|| player.poll().device_error);
        let watched = Instant::now();
        while card.times_opened() < 3 {
            assert_eq!(player.poll().phase, PlaybackPhase::Playing);
            assert!(watched.elapsed() < Duration::from_secs(5), "карту не ищут");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(player.card_report().returns, 0);
    }
}

/// Самый большой скачок между соседними отсчётами; до и после звука — тишина.
fn steepest(sound: &[f32]) -> f32 {
    let padded: Vec<f32> = [&[0.0], sound, &[0.0]].concat();
    let steps = padded.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    steps.fold(0.0, f32::max)
}

/// Ровный уровень 0,5 при любом повороте событий начинается и кончается прямой заданной длины.
#[test]
fn sound_never_starts_or_breaks_off_with_a_click() {
    const LEVEL: f32 = 0.5;
    type Event = fn(&mut Callback);
    let play = |edge_frames: usize, period: usize, then: Event| {
        let (mut producer, consumer) = RingBuffer::new(4_096);
        while producer.push(LEVEL).is_ok() {}
        let speakers = Speakers::default();
        let length = Duration::from_secs_f64(edge_frames as f64 / f64::from(RATE));
        speakers.set_soft_edge(SoftEdge::new(length));
        let control = Arc::new(CardControl::new());
        control.set_playing(true);
        let intake = Intake::new(consumer, speakers.dial());
        let mut callback = Callback::new(control, intake, speakers.dial(), RATE, 2);
        let mut heard = Vec::new();
        let mut output = vec![0.0; period * 2];
        let mut fill = |callback: &mut Callback, times: usize| {
            for _ in 0..times {
                callback.fill(&mut output, Duration::ZERO);
                heard.extend(output.iter().step_by(2));
            }
        };
        fill(&mut callback, 1_000 / period);
        then(&mut callback);
        fill(&mut callback, 3_000 / period);
        heard
    };
    let events: [(&str, Event); 3] = [
        ("пауза", |callback| callback.control.set_playing(false)),
        ("прыжок", |callback| {
            callback.control.forget_sound();
        }),
        ("звук кончился", |_| {}),
    ];
    for (name, event) in events {
        for (edge, period) in [(240, 512), (240, 64), (240, 100), (48, 512), (480, 37)] {
            let heard = play(edge, period, event);
            let slope = LEVEL / edge as f32;
            let step = steepest(&heard);
            assert!(step < slope * 1.01, "{name}, {edge} по {period}: {step}");
            let full = heard.iter().position(|sample| *sample == LEVEL);
            assert_eq!(full, Some(edge - 1), "{name}: край своей длины");
            assert_eq!(heard.last(), Some(&0.0), "{name}: дальше тихо");
        }
        // Без края всё как есть: звук сразу полный и обрывается сразу.
        let heard = play(0, 512, event);
        assert_eq!((heard[0], steepest(&heard)), (LEVEL, LEVEL), "{name}");
    }
}

/// Ровный уровень 0,5: любой обрыв равен ему самому.
fn level_montage() -> Timeline {
    let level = media(
        "half.wav",
        "-f lavfi -i aevalsrc=0.5|0.5:s=48000:d=4 -c:a pcm_f32le",
    );
    let mut montage = timeline(Vec::new());
    montage.audio_clips = vec![audio_clip(1, level, 0.0, 4.0, 0.0)];
    montage
}

/// То же через весь проигрыватель: пуск, прыжок на ходу и пауза. Край берётся из настройки.
#[test]
fn playback_starts_jumps_and_stops_without_a_click() {
    let listen = |edge: Option<SoftEdge>| {
        let card = StandCard::default();
        let player = player_on(&card, level_montage());
        if let Some(edge) = edge {
            player.set_soft_edge(edge);
        }
        let reached = |first: i64| {
            let run = player.card_report().run;
            run.filter(|run| run.first_frame == first && run.frames > 5_000)
        };
        player.seek(seconds(1.0));
        player.play(1.0);
        wait_for(|| reached(48_000));
        player.seek(seconds(2.0));
        wait_for(|| reached(96_000));
        player.pause();
        wait_for(|| card.played().ends_with(&[0.0; 512]).then_some(()));
        assert_eq!(
            player.card_report().shortages,
            0,
            "провалы испортили бы замер"
        );
        steepest(&card.played())
    };
    let slope = |frames: f32| 0.5 / frames * 1.01;
    assert!(listen(None) < slope(240.0));
    let longer = SoftEdge::new(Duration::from_millis(20));
    assert!(listen(Some(longer)) < slope(960.0));
    assert_eq!(listen(Some(SoftEdge::NONE)), 0.5);
}

/// Клип удалили, пока он играет: в динамиках он стихает, а с резким краем обрывается, как прежде.
#[test]
fn a_clip_deleted_during_playback_does_not_click_in_the_speakers() {
    let listen = |edge: SoftEdge| {
        let card = StandCard::default();
        let player = player_on(&card, level_montage());
        player.set_soft_edge(edge);
        player.play(1.0);
        wait_for(|| player.card_report().run.filter(|run| run.frames > 5_000));
        let mut empty = level_montage();
        empty.audio_clips.clear();
        player.set_content(Arc::new(empty), crate::test_support::CANVAS);
        wait_for(|| card.played().ends_with(&[0.0; 512]).then_some(()));
        assert_eq!(player.poll().phase, PlaybackPhase::Playing);
        steepest(&card.played())
    };
    assert!(listen(SoftEdge::default()) < 0.5 / 240.0 * 1.01);
    assert_eq!(listen(SoftEdge::NONE), 0.5);
}

/// Слышно ли показ, спрашивают из чужого потока, и ответ верен, даже когда самого показа никто не ведёт: на паузе, без колонок, в монтаже без звука
/// и после конца его не слышно.
#[test]
fn a_show_is_heard_only_while_it_sounds() {
    let card = StandCard::default();
    let mut montage = ramp_montage();
    montage.duration = MediaTime::from_secs_f64(0.4);
    let player = player_on(&card, montage);
    let sounding = player.sounding();
    let is_heard = || std::thread::scope(|threads| threads.spawn(|| sounding()).join().unwrap());
    assert!(!is_heard(), "ещё не играли");
    player.play(1.0);
    assert!(is_heard());
    player.set_muted(true);
    assert!(!is_heard(), "колонки выключены");
    player.set_muted(false);
    assert!(is_heard());
    // Окно свёрнуто: проигрывателя больше никто не опрашивает, а показ доходит до конца.
    wait_for(|| (!is_heard()).then_some(()));
    player.seek(MediaTime::ZERO);
    player.play(1.0);
    assert!(is_heard());
    player.pause();
    assert!(!is_heard());

    let silent = player_on(&card, crate::test_support::timeline(Vec::new()));
    silent.play(1.0);
    assert!(!silent.sounding()(), "звучать нечему");
}

/// Карта с другой частотой: место в монтаже то же, а отсчёты её собственные. И когда такая карта приходит на смену прежней посреди игры.
#[test]
fn a_card_of_another_rate_plays_the_very_same_place() {
    const OTHER: u32 = 44_100;
    let card = StandCard::default();
    let player = player_on(&card, ramp_montage());
    player.play(1.0);
    let played = |hertz: u32| {
        wait_for(|| {
            let run = player.card_report().run?;
            let is_long = u64::from(hertz) / 4 < run.frames;
            (run.sample_rate == hertz && is_long).then_some(run)
        })
    };
    played(RATE);
    card.unplug();
    wait_for(|| player.poll().device_error);
    card.choose_rate(OTHER);
    card.plug_back();
    let run = played(OTHER);
    // Громкость растёт на 0,1 в секунду: по последнему отсчёту видно, какое место монтажа играет карта.
    let heard = f64::from(*card.played().last().unwrap()) * 10.0;
    let told = player.card_report().run.unwrap().place() as f64 / f64::from(OTHER);
    assert!(
        (heard - told).abs() < 0.05,
        "{heard} вместо {told}, {run:?}"
    );
    let position = player.position().as_secs_f64();
    assert!((heard - position).abs() < 0.1, "{heard} против {position}");
}

/// Часы подставной карты можно пустить быстрее: звук тогда уходит вперёд системных часов на названную долю.
#[test]
fn a_hasty_card_takes_the_sound_faster_than_the_system_counts() {
    /// Столько у настоящих карт не бывает, зато видно за секунду.
    const HASTE: i64 = 100_000;
    let card = StandCard::default();
    card.run_fast_by(HASTE);
    let player = player_on(&card, ramp_montage());
    player.play(1.0);
    let (began, first) = wait_for(|| {
        let run = player.card_report().run?;
        (run.frames > 4_800).then(|| (Instant::now(), run.frames))
    });
    std::thread::sleep(Duration::from_millis(1_500));
    let (now, last) = (Instant::now(), player.card_report().run.unwrap().frames);
    let by_system = (now - began).as_secs_f64() * f64::from(RATE);
    let haste = (last - first) as f64 / by_system - 1.0;
    assert!((0.07..0.13).contains(&haste), "{haste}");
}
