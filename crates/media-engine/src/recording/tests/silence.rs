//! Никто не отвечает: диск, который завис посреди речи, и микрофон, который никак не откроется.
use super::{
    losses::{Bench, SLOW_RATE},
    *,
};
use crate::recording::stand::{BadDisk, Then, Trouble, samples_in};

const SOON: Duration = Duration::from_millis(80);

fn bench(name: &str) -> Bench {
    Bench::with(
        name,
        RecordingRules {
            stock: Duration::from_secs(60),
            confirm_every: Duration::from_millis(15),
            lead_in: Duration::ZERO,
            disk_answers_within: SOON,
            device_answers_within: LONG,
        },
    )
}

impl Bench {
    /// Замолкает папка проекта, а запасная на другом накопителе.
    fn usual_folder_falls_silent(&self) {
        let usual = self.home.join("usual");
        self.disk.change(|own| {
            own.hangs = true;
            own.hangs_in = Some(usual);
        });
    }
}

/// Диск проекта замолчал посреди речи и больше не ответил. Продолжение лежит в запасной папке, подтверждённое раньше — в прежнем файле, и не пропало ничего. К замолчавшему диску после этого
/// не обращаются: каждая просьба стоила бы ещё одного срока, а то и зависшего окна.
#[test]
fn a_disk_that_falls_silent_is_left_for_the_spare_folder() {
    let mut bench = bench("silent");
    bench.says(3000);
    assert!(bench.catches_up());
    bench.usual_folder_falls_silent();
    bench.says(2000);
    assert!(bench.catches_up());
    bench.says(500);
    let phase = bench.ends();
    let RecordingPhase::Finished(take) = phase else {
        panic!("{phase:?}");
    };
    assert_eq!(bench.disk.trouble().asked_in_silence, 1, "просили снова");
    assert_eq!((take.parts.len(), take.parts[0].is_rescued), (1, true));
    assert_eq!((take.lost, take.interrupted), (LostSound::default(), None));
    assert_eq!(take.length.to_samples(SLOW_RATE), 5500);
    let first = bench.home.join("usual").join("Voice 1 (unfinished).wav");
    assert_eq!(bench.recorder.left(), std::slice::from_ref(&first));
    let mut found = vec![false; bench.model.len()];
    for path in [&first, &take.parts[0].path] {
        let samples = samples_in(path);
        samples.into_iter().for_each(|number| found[number] = true);
    }
    assert!(found.iter().all(|is_found| *is_found), "сказанное пропало");
}

/// Систему выключают, а диска ждали бы ещё минуту. Ждать перестают сразу, и сказанное ложится в запасную папку.
#[test]
fn a_hurry_reaches_the_one_who_already_waits() {
    let mut bench = Bench::with(
        "hurry",
        RecordingRules {
            confirm_every: Duration::from_millis(15),
            lead_in: Duration::ZERO,
            ..RULES
        },
    );
    bench.says(1000);
    assert!(bench.catches_up());
    bench.usual_folder_falls_silent();
    bench.says(500);
    sleep(SOON * 2);
    assert!(bench.recorder.unsaved() > Some(MediaTime::ZERO), "ещё ждут");
    let asked = Instant::now();
    bench.recorder.hurries(SOON, Instant::now() + LONG);
    let phase = bench.ends();
    assert!(asked.elapsed() < LONG / 4);
    let RecordingPhase::Finished(take) = phase else {
        panic!("{phase:?}");
    };
    assert!(take.parts[0].is_rescued && take.lost.is_none());
    assert_eq!(take.length.to_samples(SLOW_RATE), 1500);
}

/// Систему выключают, а диск полон везде. Спросить человека уже нельзя, поэтому места ищут до самого срока: освободилось — сказанное в файле. Не освободилось — запись кончается в срок и называет
/// пропажу.
#[test]
fn full_disks_are_asked_again_until_the_program_is_over() {
    for is_freed in [true, false] {
        let mut bench = Bench::with(
            "last-call",
            RecordingRules {
                confirm_every: Duration::from_millis(15),
                lead_in: Duration::ZERO,
                ..RULES
            },
        );
        bench.says(1000);
        assert!(bench.catches_up());
        let until = Instant::now() + SOON * 8;
        bench.recorder.hurries(SOON, until);
        bench.disk.change(|own| {
            own.bytes_left = Some(0);
            own.then = Then::IsDead;
        });
        bench.says(500);
        bench.recorder.finish();
        sleep(SOON * 2);
        assert_eq!(bench.recorder.phase(), RecordingPhase::Recording, "сдались");
        if is_freed {
            bench.disk.change(|own| *own = Trouble::default());
        }
        let phase = bench.ends();
        bench.is_accounted_for(&phase, "места искали до конца");
        let lost = bench.recorder.lost().whole();
        let missing = if is_freed { 0 } else { 500 };
        assert_eq!(lost.to_samples(SLOW_RATE), missing);
        assert_eq!(Instant::now() < until, is_freed);
    }
}

/// Молчат все папки разом. Сказанное ждёт в памяти, сколько бы ни пришлось, и сколько его там, известно. Диск ответил — оно в файле.
#[test]
fn what_was_said_waits_for_the_disk_as_long_as_it_takes() {
    let mut bench = bench("all-silent");
    bench.says(1000);
    assert!(bench.catches_up());
    bench.disk.change(|own| own.hangs = true);
    bench.says(2000);
    bench.is_heard();
    bench.recorder.finish();
    sleep(SOON * 8);
    assert_eq!(bench.recorder.phase(), RecordingPhase::Recording, "сдались");
    assert!(!bench.recorder.is_microphone_open());
    let unsaved = bench.recorder.unsaved().unwrap();
    assert_eq!(unsaved.to_samples(SLOW_RATE), 2000);
    bench.disk.change(|own| own.hangs = false);
    let phase = bench.ends();
    bench.is_accounted_for(&phase, "диск ожил");
    assert!(bench.recorder.lost().is_none());
    assert_eq!(bench.recorder.unsaved(), None);
}

/// Диск молчит с самого начала: запись идёт в запасной папке, а файл, который он всё-таки завёл потом, не остаётся.
#[test]
fn a_file_that_came_too_late_is_not_left_behind() {
    let home = scratch("late-file");
    let disk = BadDisk::default();
    let usual = home.join("usual");
    disk.change(|own| {
        own.hangs = true;
        own.hangs_in = Some(usual.join("Voice 1 (unfinished).wav"));
    });
    let rules = RecordingRules {
        disk_answers_within: SOON,
        ..RULES
    };
    let place = (folders(&home), Arc::new(disk.clone()) as Arc<dyn Disk>);
    let ways = (Cutoff::never(), silent_wake());
    let recorder = Recorder::start_with(place, rules, ways, steady(1.0, Instant::now()));
    wait_for(&recorder, |_| recorder.peaks_after(0).len() == 50);
    recorder.finish();
    assert!(take_of(&recorder).parts[0].is_rescued);
    disk.change(|own| own.hangs = false);
    sleep(SOON * 3);
    assert!(is_empty(&usual));
    std::fs::remove_dir_all(home).unwrap();
}

/// Система открыла микрофон, а на просьбе слушать повисла. Запись кончается в срок, но знак горит: слушает ли устройство, не знает никто. Ответила — оно тут же закрывается.
#[test]
fn a_device_that_hangs_half_open_keeps_its_light_but_not_the_recording() {
    let home = scratch("device-half-open");
    let (release, released) = mpsc::channel::<()>();
    let open = move |maker: FeedMaker| {
        maker.may_listen()?;
        let _ = released.recv();
        steady(1.0, Instant::now())(maker)
    };
    let rules = RecordingRules {
        device_answers_within: SOON,
        ..RULES
    };
    let place = (folders(&home), Arc::new(RealDisk) as Arc<dyn Disk>);
    let ways = (Cutoff::never(), silent_wake());
    let recorder = Recorder::start_with(place, rules, ways, open);
    let silent = RecordingPhase::Failed(EngineError::MicrophoneSilent);
    assert_eq!(wait_for(&recorder, is_over), silent);
    let sign = recorder.microphone();
    assert_eq!(
        sign,
        MicrophoneSign::DoesNotAnswer,
        "знак погас раньше устройства"
    );
    assert!(is_empty(&home.join("usual")));
    drop(release);
    is_shut_at_last(&recorder);
    assert!(!recorder.has_speech(), "подслушали");
    std::fs::remove_dir_all(home).unwrap();
}

/// Система не открывает микрофон и не отказывает. Ждут до срока, и причина названа. Слушает ли устройство, не знает никто, поэтому знак горит и говорит, что оно не отвечает. Следующей записи это не
/// мешает. Устройство ответит потом — слушать ему уже не дадут, и знак погаснет.
#[test]
fn a_device_that_never_answers_does_not_hold_the_next_recording() {
    let home = scratch("device-silent");
    let (release, released) = mpsc::channel::<()>();
    let listened = Arc::new(AtomicBool::new(false));
    let (own, (tell, told)) = (Arc::clone(&listened), mpsc::channel());
    let open = move |maker: FeedMaker| {
        let _ = released.recv();
        let answer = maker.may_listen();
        tell.send(answer.clone()).unwrap();
        answer?;
        own.store(true, Ordering::Release);
        steady(1.0, Instant::now())(maker)
    };
    let rules = RecordingRules {
        device_answers_within: SOON,
        ..RULES
    };
    let start = |open: Box<dyn FnOnce(FeedMaker) -> Result<(Played, u32)> + Send>| {
        let place = (folders(&home), Arc::new(RealDisk) as Arc<dyn Disk>);
        Recorder::start_with(place, rules, (Cutoff::never(), silent_wake()), open)
    };
    let hung = start(Box::new(open));
    let asked = Instant::now();
    while !hung.is_microphone_open() {
        assert!(asked.elapsed() < LONG, "устройство не просят");
    }
    let silent = RecordingPhase::Failed(EngineError::MicrophoneSilent);
    assert_eq!(wait_for(&hung, is_over), silent);
    assert_eq!(hung.microphone(), MicrophoneSign::DoesNotAnswer);
    assert!(is_empty(&home.join("usual")));

    let next = start(Box::new(steady(1.0, Instant::now())));
    wait_for(&next, |_| next.peaks_after(0).len() == 50);
    next.finish();
    take_of(&next);

    drop(release);
    assert!(told.recv().unwrap().is_err(), "пустили");
    is_shut_at_last(&hung);
    assert!(!listened.load(Ordering::Acquire));
    std::fs::remove_dir_all(home).unwrap();
}

/// Где система молчит, хотя устройство уже слышит.
#[derive(Clone, Copy, Debug)]
enum Mute {
    /// Не отвечает, открыла ли.
    Opening,
    /// Не возвращается из просьбы слушать.
    Starting,
    /// Не закрывает.
    Closing,
}

/// Держит источник открытым, пока не отпустят проверку.
struct Stuck(
    #[expect(dead_code, reason = "держит источник включённым")] Feed,
    Option<mpsc::Receiver<()>>,
);

impl Drop for Stuck {
    fn drop(&mut self) {
        if let Some(released) = &self.1 {
            let _ = released.recv();
        }
    }
}

/// Система замолчала об устройстве навсегда: пока открывала, пускала или закрывала. Звук от него уже шёл, и всё сказанное лежит в файле, не дожидаясь её. Знак при этом горит: сперва «слушает»,
/// а когда выйдет срок — «не отвечает».
#[test]
fn words_reach_the_file_though_the_system_never_answers() {
    for mute in [Mute::Opening, Mute::Starting, Mute::Closing] {
        let home = scratch("mute");
        let (release, released) = mpsc::channel::<()>();
        let open = move |maker: FeedMaker| {
            let mut feed = maker.feed(SLOW_RATE, 1);
            feed.accept(&[0.5f32; 700], Instant::now());
            if matches!(mute, Mute::Opening) {
                let _ = released.recv();
                maker.may_listen()?;
                return Ok((Stuck(feed, None), SLOW_RATE));
            }
            maker.may_listen()?;
            if matches!(mute, Mute::Starting) {
                let _ = released.recv();
                return Ok((Stuck(feed, None), SLOW_RATE));
            }
            Ok((Stuck(feed, Some(released)), SLOW_RATE))
        };
        let rules = RecordingRules {
            lead_in: Duration::ZERO,
            device_answers_within: SOON * 4,
            ..RULES
        };
        let place = (folders(&home), Arc::new(RealDisk) as Arc<dyn Disk>);
        let ways = (Cutoff::never(), silent_wake());
        let recorder = Recorder::start_with(place, rules, ways, open);
        wait_for(&recorder, |_| recorder.has_speech());
        // Остановили сразу же: ответа системы ещё нет и не будет.
        recorder.finish();
        let take = take_of(&recorder);
        assert_eq!(take.length.to_samples(SLOW_RATE), 700, "{mute:?}");
        assert!(
            take.lost.is_none() && take.interrupted.is_none(),
            "{mute:?}: {take:?}"
        );
        assert_eq!(recorder.unsaved(), None, "{mute:?}");
        let until = Instant::now() + LONG;
        while recorder.microphone() != MicrophoneSign::DoesNotAnswer {
            assert!(recorder.is_microphone_open(), "{mute:?}: знак погас");
            assert!(
                Instant::now() < until,
                "{mute:?}: {:?}",
                recorder.microphone()
            );
            sleep(Duration::from_millis(1));
        }
        drop(release);
        is_shut_at_last(&recorder);
        std::fs::remove_dir_all(home).unwrap();
    }
}
