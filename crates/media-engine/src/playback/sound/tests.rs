//! Звук без звуковой карты: её вызов зовут руками, а целый поток звука играет на подставной.
use super::{
    callback::{Callback, CardControl},
    card::{CardCalls, CardHost, CardShape},
    *,
};
use crate::test_support::seconds;
use rtrb::{Producer, RingBuffer};
use stand::{RATE, StandCard, player_on, ramp_montage, wait_for};

mod guard;
mod stand;

/// Колбэк, который уже играет, и писатель его буфера.
fn callback(device_channels: usize) -> (Producer<f32>, Callback, Speakers) {
    let (producer, consumer) = RingBuffer::new(64);
    let speakers = Speakers::default();
    let control = Arc::new(CardControl::new());
    control.set_playing(true);
    let callback = Callback::new(control, consumer, speakers.dial(), 48_000, device_channels);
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
