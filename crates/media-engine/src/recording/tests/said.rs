//! Сказанное не теряется: отменить можно только то, чего ещё не говорили.
use super::{
    losses::{Bench, SLOW_RATE},
    *,
};

fn rules(lead_in: Duration) -> RecordingRules {
    RecordingRules {
        confirm_every: Duration::from_millis(15),
        lead_in,
        ..RULES
    }
}

/// Отменили, а после отсчёта уже говорили. Кадров окну не давали, и знать об этом оно не могло. Запись остаётся целой. Не говорили — файла нет.
#[test]
fn a_cancelled_recording_goes_away_only_when_nothing_was_said() {
    for (lead_in, heard) in [
        (0, 1),
        (0, 3000),
        (500, 501),
        (500, 2000),
        (500, 500),
        (0, 0),
    ] {
        let note = format!("отсчёт {lead_in}, прозвучало {heard}");
        let mut bench = Bench::with("said", rules(Duration::from_millis(lead_in)));
        bench.says(heard);
        bench.is_heard();
        let is_said = heard > lead_in as usize;
        assert_eq!(bench.recorder.has_speech(), is_said, "{note}");
        // Пока устройство слушает, последнее слово ещё может прийти, и «беречь нечего» сказать нельзя.
        assert!(bench.recorder.unsaved().is_some(), "{note}");
        bench.recorder.abandon();
        let phase = wait_for(&bench.recorder, is_over);
        assert_eq!(bench.recorder.unsaved(), None, "{note}");
        if is_said {
            bench.is_accounted_for(&phase, &note);
            let RecordingPhase::Finished(take) = phase else {
                panic!("{note}: {phase:?}");
            };
            assert_eq!(take.length.to_samples(SLOW_RATE), heard as i64, "{note}");
            // Дубль готов, и отмена до него уже не дотянется.
            bench.recorder.abandon();
            sleep(Duration::from_millis(50));
            assert!(take.parts[0].path.exists(), "{note}");
        } else {
            assert!(
                matches!(phase, RecordingPhase::Failed(_)),
                "{note}: {phase:?}"
            );
            assert!(is_empty(&bench.home.join("usual")), "{note}");
        }
    }
}

/// Последнее слово ещё лежит у карты, а запись уже отменили. Движок его не слышал, но и потерять не вправе. И как только знак погас, о сказанном известно всё: раньше этого программе не отвечают.
#[test]
fn the_word_the_card_still_holds_is_not_lost() {
    for _ in 0..20 {
        let mut bench = Bench::with("held-word", rules(Duration::from_millis(500)));
        bench.says(503);
        bench.recorder.abandon();
        while bench.recorder.is_microphone_open() {
            // Дубль мог и дописаться, пока спрашивали.
            let is_known = bench.recorder.unsaved().is_some() || is_over(&bench.recorder.phase());
            assert!(is_known, "сохранять нечего?");
            std::hint::spin_loop();
        }
        assert!(bench.recorder.has_speech(), "знак погас раньше времени");
        let phase = wait_for(&bench.recorder, is_over);
        bench.is_accounted_for(&phase, "слово у карты");
        assert!(matches!(phase, RecordingPhase::Finished(_)), "{phase:?}");
    }
}

/// Запись отменили на отсчёте, а карта микрофон не отпускает. Беречь в ней нечего, и закрытие программы такую не ждёт. А сказали хоть что-то — ждёт.
#[test]
fn a_card_that_holds_on_keeps_nobody_waiting_for_silence() {
    struct Slow(#[expect(dead_code, reason = "держит источник включённым")] Feed);
    impl Drop for Slow {
        fn drop(&mut self) {
            sleep(Duration::from_millis(600));
        }
    }
    for lead_in in [LONG, Duration::ZERO] {
        let home = scratch("holds-on");
        let place = (folders(&home), Arc::new(RealDisk) as Arc<dyn Disk>);
        let ways = (Cutoff::never(), silent_wake());
        let recorder = Recorder::start_with(place, rules(lead_in), ways, |maker: FeedMaker| {
            let (feed, rate) = steady(1.0, Instant::now())(maker)?;
            Ok((Slow(feed), rate))
        });
        wait_for(&recorder, |_| recorder.peaks_after(0).len() == 50);
        recorder.abandon();
        // Сказанное лежит в файле, хотя устройство всё ещё держат. А не сказали ничего — и ждать нечего.
        let phase = wait_for(&recorder, is_over);
        assert!(recorder.is_microphone_open(), "устройство ещё не отпустило");
        assert_eq!(recorder.unsaved(), None, "{lead_in:?}");
        let is_kept = matches!(phase, RecordingPhase::Finished(_));
        assert_eq!(is_kept, lead_in.is_zero(), "{phase:?}");
        is_shut_at_last(&recorder);
        std::fs::remove_dir_all(home).unwrap();
    }
}

/// Отсчёт кончается по часам микрофона: от первого звука, а не от первого кадра окна.
#[test]
fn the_speech_begins_when_the_countdown_of_the_microphone_ends() {
    let lead_in = Duration::from_millis(400);
    let home = scratch("since");
    let captured = Instant::now();
    let place = (folders(&home), Arc::new(RealDisk) as Arc<dyn Disk>);
    let ways = (Cutoff::never(), silent_wake());
    let recorder = Recorder::start_with(place, rules(lead_in), ways, steady(1.0, captured));
    wait_for(&recorder, |_| recorder.has_speech());
    assert_eq!(recorder.speech_since(), Some(captured + lead_in));
    recorder.finish();
    take_of(&recorder);
    std::fs::remove_dir_all(home).unwrap();
}
