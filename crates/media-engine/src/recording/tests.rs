//! Запись от звука карты до файла, который читает сам движок.
use super::*;
use crate::{analysis, test_support};
use std::{path::Path, sync::atomic::AtomicU32, thread::sleep};

const RATE: u32 = 48_000;

/// Новый путь: запись не перезаписывает готовые файлы.
/// Место известно заранее.
fn at(path: &Path) -> impl FnOnce() -> Result<PathBuf> + Send + 'static {
    let path = path.to_owned();
    move || Ok(path)
}

fn new_path(name: &str) -> PathBuf {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let name = format!(
        "fasticreator-take-{}-{number}-{name}.wav",
        std::process::id()
    );
    std::env::temp_dir().join(name)
}

fn silent_wake() -> Wake {
    Arc::new(|| {})
}

fn wait_for(recorder: &Recorder, wanted: impl Fn(&RecordingPhase) -> bool) -> RecordingPhase {
    let patience = Instant::now() + Duration::from_secs(10);
    loop {
        let phase = recorder.phase();
        if wanted(&phase) {
            return phase;
        }
        assert!(Instant::now() < patience, "{phase:?}");
        sleep(Duration::from_millis(2));
    }
}

fn is_over(phase: &RecordingPhase) -> bool {
    matches!(
        phase,
        RecordingPhase::Finished(_) | RecordingPhase::Failed(_)
    )
}

/// Включённый источник, который уже отдал весь звук.
type Played = Feed;

/// Источник отдаёт `seconds` звука ровного уровня, первый отсчёт прозвучал в `captured`.
fn steady(
    seconds: f64,
    captured: Instant,
) -> impl FnOnce(FeedMaker) -> Result<(Played, u32)> + Send + 'static {
    move |maker| {
        let mut feed = maker.feed(RATE, 2);
        let block = vec![0.5f32; 960 * 2];
        for index in 0..(seconds * 50.0) as u32 {
            feed.accept(&block, captured + Duration::from_millis(20) * index);
        }
        Ok((feed, RATE))
    }
}

fn read_back(path: &Path) -> analysis::HeardFile {
    analysis::listen(path, 10, |_| false).unwrap()
}

#[test]
fn a_take_is_a_file_the_engine_plays() {
    let captured = Instant::now();
    let path = new_path("whole");
    let recorder = Recorder::start_with(at(&path), silent_wake(), steady(2.0, captured));
    wait_for(&recorder, |_| recorder.peaks_after(0).len() == 100);
    assert!(recorder.peaks_after(0).iter().all(|peak| *peak == 0.5));
    assert_eq!(recorder.peaks_after(98).len(), 2);
    assert_eq!(recorder.peaks_after(1000), Vec::<f32>::new());
    recorder.finish();
    let RecordingPhase::Finished(take) = wait_for(&recorder, is_over) else {
        panic!("дубль должен получиться");
    };
    assert_eq!(take.path, path);
    assert_eq!(take.length, test_support::seconds(2.0));
    assert_eq!(take.captured_at, captured);
    assert_eq!(take.interrupted, None);
    let heard = read_back(&path);
    std::fs::remove_file(&path).unwrap();
    assert!(heard.loudness.loudness().is_some());
}

#[test]
fn a_file_is_readable_while_it_is_still_being_written() {
    let path = new_path("crash");
    let recorder = Recorder::start_with(at(&path), silent_wake(), steady(3.5, Instant::now()));
    wait_for(&recorder, |_| recorder.peaks_after(0).len() == 175);
    // Так файл выглядел бы, если бы редактор исчез прямо сейчас.
    let copy = new_path("copy");
    std::fs::copy(&path, &copy).unwrap();
    assert!(read_back(&copy).loudness.loudness().is_some());
    drop(recorder);
    for path in [path, copy] {
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn an_abandoned_recording_cleans_up_without_making_anyone_wait() {
    // Микрофон включается целую секунду, а запись уже отменили.
    let slow = |maker: FeedMaker| {
        sleep(Duration::from_secs(1));
        steady(1.0, Instant::now())(maker)
    };
    for drop_silently in [false, true] {
        let path = new_path("slow");
        let recorder = Recorder::start_with(at(&path), silent_wake(), slow);
        let asked = Instant::now();
        if drop_silently {
            drop(recorder);
        } else {
            recorder.abandon();
        }
        assert!(asked.elapsed() < Duration::from_millis(500));
        sleep(Duration::from_millis(1300));
        assert!(!path.exists());
    }
    // Уже пошла запись: файл исчезает вместе с ней.
    let path = new_path("abandoned");
    let recorder = Recorder::start_with(at(&path), silent_wake(), steady(1.0, Instant::now()));
    wait_for(&recorder, |phase| *phase == RecordingPhase::Recording);
    assert!(path.exists());
    recorder.abandon();
    let patience = Instant::now() + Duration::from_secs(5);
    while path.exists() {
        assert!(Instant::now() < patience, "файл остался");
        sleep(Duration::from_millis(5));
    }
}

/// Дубль уже дописан, а он не нужен. Файл исчезает и тогда, и ждать этого никого не просят.
#[test]
fn abandoning_a_finished_take_removes_its_file() {
    let path = new_path("unwanted");
    let recorder = Recorder::start_with(at(&path), silent_wake(), steady(1.0, Instant::now()));
    wait_for(&recorder, |phase| *phase == RecordingPhase::Recording);
    recorder.finish();
    assert!(matches!(
        wait_for(&recorder, is_over),
        RecordingPhase::Finished(_)
    ));
    assert!(path.exists());
    recorder.abandon();
    let patience = Instant::now() + Duration::from_secs(5);
    while path.exists() {
        assert!(Instant::now() < patience, "файл остался");
        sleep(Duration::from_millis(5));
    }
}

/// Запись не отпускает: карта или диск задумались. Ждать её перестали, а сказанное всё равно дописано до конца.
#[test]
fn a_recording_left_alone_still_saves_what_was_said() {
    struct Slow(#[expect(dead_code, reason = "держит источник включённым")] Feed);
    impl Drop for Slow {
        fn drop(&mut self) {
            sleep(Duration::from_secs(1));
        }
    }
    let path = new_path("left");
    let open = |maker: FeedMaker| {
        let (feed, rate) = steady(1.0, Instant::now())(maker)?;
        Ok((Slow(feed), rate))
    };
    let recorder = Recorder::start_with(at(&path), silent_wake(), open);
    wait_for(&recorder, |phase| *phase == RecordingPhase::Recording);
    let shared = recorder.shared.clone();
    let asked = Instant::now();
    recorder.leave();
    assert!(asked.elapsed() < Duration::from_millis(500), "её ждали");
    let patience = Instant::now() + Duration::from_secs(10);
    let take = loop {
        let phase = shared.lock().phase.clone();
        match phase {
            RecordingPhase::Finished(take) => break take,
            RecordingPhase::Failed(error) => panic!("запись пропала: {error}"),
            _ => assert!(Instant::now() < patience, "файл не дописан"),
        }
        sleep(Duration::from_millis(5));
    };
    assert_eq!(take.length, test_support::seconds(1.0));
    assert!(path.exists());
    std::fs::remove_file(&path).unwrap();
}

/// Папку ищет поток записи: сколько бы диск ни думал, просивший свободен. Негде писать — микрофон и не включали.
#[test]
fn the_place_is_found_aside_and_before_the_microphone() {
    let (tell, told) = std::sync::mpsc::channel::<Result<PathBuf>>();
    let place = move || told.recv().unwrap();
    let opened = Arc::new(AtomicBool::new(false));
    let own = Arc::clone(&opened);
    let open = move |maker: FeedMaker| {
        own.store(true, Ordering::Release);
        steady(1.0, Instant::now())(maker)
    };
    let recorder = Recorder::start_with(place, silent_wake(), open);
    assert_eq!(recorder.phase(), RecordingPhase::Opening);
    let error = EngineError::Output {
        path: "/nowhere".into(),
        reason: "диск только для чтения".into(),
    };
    tell.send(Err(error.clone())).unwrap();
    assert_eq!(wait_for(&recorder, is_over), RecordingPhase::Failed(error));
    assert!(!opened.load(Ordering::Acquire), "микрофон включали зря");
}

#[test]
fn failures_leave_no_empty_files_and_keep_what_was_said() {
    let refused =
        |_: FeedMaker| -> Result<(Feed, u32)> { Err(EngineError::Microphone("занят".into())) };
    let path = new_path("refused");
    let recorder = Recorder::start_with(at(&path), silent_wake(), refused);
    let failed = RecordingPhase::Failed(EngineError::Microphone("занят".into()));
    assert_eq!(wait_for(&recorder, is_over), failed);
    assert!(!path.exists());

    let silent = |maker: FeedMaker| Ok((maker.feed(RATE, 1), RATE));
    let recorder = Recorder::start_with(at(&path), silent_wake(), silent);
    wait_for(&recorder, |phase| *phase == RecordingPhase::Recording);
    recorder.finish();
    assert!(matches!(
        wait_for(&recorder, is_over),
        RecordingPhase::Failed(EngineError::Microphone(_))
    ));
    assert!(!path.exists());

    // Микрофон выдернули на второй секунде: сказанное до этого цело.
    let unplugged = |maker: FeedMaker| {
        let opened = steady(1.0, Instant::now())(FeedMaker {
            gauge: maker.gauge.clone(),
            consumer: maker.consumer.clone(),
        });
        maker
            .gauge
            .note_failure(EngineError::Microphone("отключён".into()));
        opened
    };
    let recorder = Recorder::start_with(at(&path), silent_wake(), unplugged);
    let RecordingPhase::Finished(take) = wait_for(&recorder, is_over) else {
        panic!("записанное должно остаться");
    };
    assert_eq!(take.length, test_support::seconds(1.0));
    assert!(take.interrupted.is_some());

    // Прошлый дубль под тем же именем не перезаписывается.
    let before = std::fs::read(&path).unwrap();
    let recorder = Recorder::start_with(at(&path), silent_wake(), steady(0.5, Instant::now()));
    assert!(matches!(
        wait_for(&recorder, is_over),
        RecordingPhase::Failed(EngineError::Output { .. })
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_file(&path).unwrap();
}

fn feed(room: usize, channels: u16) -> (Feed, rtrb::Consumer<f32>, Arc<Gauge>) {
    let (producer, consumer) = RingBuffer::new(room);
    let gauge = Arc::new(Gauge::default());
    let feed = Feed::new(producer, gauge.clone(), 1000, channels);
    (feed, consumer, gauge)
}

fn received(consumer: &mut rtrb::Consumer<f32>) -> Vec<f32> {
    std::iter::from_fn(|| consumer.pop().ok()).collect()
}

/// Потерянное картой и не поместившееся в буфер заменяет тишина: дальнейшее не съезжает.
#[test]
fn a_late_first_answer_does_not_shift_the_take() {
    let (mut feed, _consumer, gauge) = feed(4000, 1);
    let start = Instant::now() + Duration::from_secs(10);
    let block = [0.0f32; 100];
    // Карта отвечает раз в 100 мс и опаздывает: сначала на 9 мс, потом на 3 и на 5.
    for (index, late) in [9, 3, 5].into_iter().enumerate() {
        let at = Duration::from_millis(index as u64 * 100 + late);
        feed.accept(&block, start + at);
    }
    let true_start = start + Duration::from_millis(3);
    assert_eq!(gauge.started(), Some(true_start));
    // Через секунду начало уже не меняется, даже если часы разошлись.
    for index in 3..12 {
        feed.accept(&block, start + Duration::from_millis(index * 100 + 3));
    }
    feed.accept(&block, start);
    assert_eq!(gauge.started(), Some(true_start));
}

#[test]
fn lost_sound_becomes_silence_of_the_same_length() {
    let start = Instant::now();
    let at = |milliseconds| start + Duration::from_millis(milliseconds);
    let (mut feed, mut consumer, gauge) = feed(8, 1);
    feed.accept(&[0.1f32; 2], at(0));
    gauge.note_skip();
    feed.accept(&[0.2f32; 2], at(5));
    assert_eq!(received(&mut consumer), [0.1, 0.1, 0.0, 0.0, 0.0, 0.2, 0.2]);
    assert_eq!(gauge.started(), Some(start));

    feed.accept(&[0.3f32; 10], at(7));
    assert_eq!(received(&mut consumer), [0.3; 8]);
    feed.accept(&[0.4f32; 2], at(17));
    assert_eq!(received(&mut consumer), [0.0, 0.0, 0.4, 0.4]);
}

#[test]
fn any_card_gives_one_channel() {
    let (mut feed, mut consumer, _) = feed(8, 4);
    feed.accept(
        &[0.2f32, 0.6, 9.0, 9.0, f32::NAN, 0.0, 0.0, 0.0],
        Instant::now(),
    );
    assert_eq!(received(&mut consumer), [0.4, 0.0]);
    let (mut feed, mut consumer, _) = self::feed(8, 1);
    feed.accept(&[i16::MIN, 0, 16_384], Instant::now());
    assert_eq!(received(&mut consumer), [-1.0, 0.0, 0.5]);
}

/// Монтаж играет щелчок в динамики, петля отдаёт его в микрофон, и записанный щелчок встаёт на
/// то же место монтажа. Настоящий микрофон не нужен: проверку запускает `docs/voice-loop.sh`.
#[test]
#[ignore = "нужна звуковая петля: bash docs/voice-loop.sh"]
fn a_recorded_click_lands_on_the_click_that_was_heard() {
    use crate::{playback::*, test_support::*};
    const CLICK_AT: f64 = 2.0;
    let click = media(
        "click.wav",
        "-f lavfi -i aevalsrc=0.8*between(t\\,2\\,2.01):s=48000:d=4 -c:a pcm_f32le",
    );
    let mut montage = timeline(Vec::new());
    montage.duration = seconds(4.0);
    montage.audio_clips = vec![audio_clip(1, click, 0.0, 4.0, 0.0)];
    let output = montage.canvas;
    let player = Player::new(gpu(), Arc::new(montage), output, silent_wake()).unwrap();

    let path = new_path("loop");
    let recorder = Recorder::start(at(&path), silent_wake());
    wait_for(&recorder, |phase| *phase == RecordingPhase::Recording);
    player.play(1.0);
    let mut heard = None;
    let patience = Instant::now() + Duration::from_secs(10);
    loop {
        let status = player.poll();
        // Так же привязывает дубль приложение: первая секунда проигрывания.
        if status.phase == PlaybackPhase::Playing && status.position < seconds(1.0) {
            heard = Some((status.position.as_secs_f64(), status.measured_at));
        }
        if status.phase == PlaybackPhase::Ended {
            break;
        }
        assert!(Instant::now() < patience, "{status:?}");
        sleep(Duration::from_millis(10));
    }
    recorder.finish();
    let RecordingPhase::Finished(take) = wait_for(&recorder, is_over) else {
        panic!("{:?}", recorder.phase());
    };
    let columns = analysis::listen(&path, 1000, |_| false).unwrap();
    std::fs::remove_file(&path).unwrap();
    let peaks = &columns.peaks;
    let click = peaks
        .iter()
        .position(|peak| *peak > 0.1)
        .expect("щелчок не записан");
    let (position, at) = heard.unwrap();
    let click_at = take.captured_at + Duration::from_millis(click as u64);
    let landed = if click_at >= at {
        position + (click_at - at).as_secs_f64()
    } else {
        position - (at - click_at).as_secs_f64()
    };
    println!("щелчок встал на {landed:.4} с вместо {CLICK_AT}");
    assert!((landed - CLICK_AT).abs() < 0.005, "{landed}");
}
