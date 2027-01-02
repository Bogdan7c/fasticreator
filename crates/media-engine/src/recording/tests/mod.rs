//! Запись от звука карты до файла, который читает сам движок.
mod every_call;
mod killed;
mod left;
pub(super) mod losses;
mod said;
mod silence;
mod unplaced;

use super::{
    draft::{DiskFile, Draft},
    feed::{Feed, Gap, Heard},
    *,
};
use crate::{analysis, test_support};
use std::{
    io,
    sync::{OnceLock, atomic::AtomicU32},
    thread::sleep,
};

const RATE: u32 = 48_000;

/// Своя пустая папка.
pub(super) fn scratch(name: &str) -> PathBuf {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let name = format!("fasticreator-take-{}-{number}-{name}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

pub(super) fn folders(home: &Path) -> TakeFolders {
    TakeFolders {
        usual: home.join("usual"),
        rescued: Some(home.join("rescued")),
        project: Some(home.join("film.fcreator")),
    }
}

const RULES: RecordingRules = RecordingRules {
    stock: Duration::from_secs(60),
    confirm_every: Duration::from_millis(100),
    // Всё, что подают эти проверки, звучит на отсчёте: сказанного среди него нет. Речи посвящён модуль `said`.
    lead_in: LONG,
    disk_answers_within: LONG,
    device_answers_within: LONG,
};

/// Дольше любой здешней проверки.
const LONG: Duration = Duration::from_secs(60);

fn started<Source>(
    home: &Path,
    open: impl FnOnce(FeedMaker) -> Result<(Source, u32)> + Send + 'static,
) -> Recorder {
    Recorder::start_with(
        (folders(home), Arc::new(RealDisk)),
        RULES,
        (Cutoff::never(), silent_wake()),
        open,
    )
}

fn take_of(recorder: &Recorder) -> Take {
    match wait_for(recorder, is_over) {
        RecordingPhase::Finished(take) => take,
        phase => panic!("дубль должен получиться: {phase:?}"),
    }
}

/// Рабочее имя первой записи.
fn working(home: &Path) -> PathBuf {
    home.join("usual").join("Voice 1 (unfinished).wav")
}

fn is_empty(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_none())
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

/// Ждёт, пока система отпустит устройство.
fn is_shut_at_last(recorder: &Recorder) {
    let until = Instant::now() + LONG;
    while recorder.is_microphone_open() {
        assert!(Instant::now() < until, "устройство осталось открытым");
        sleep(Duration::from_millis(1));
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
    let home = scratch("whole");
    let captured = Instant::now();
    let recorder = started(&home, steady(2.0, captured));
    wait_for(&recorder, |_| recorder.peaks_after(0).len() == 100);
    assert!(recorder.peaks_after(0).iter().all(|peak| *peak == 0.5));
    assert_eq!(recorder.peaks_after(98).len(), 2);
    assert_eq!(recorder.peaks_after(1000), Vec::<f32>::new());
    recorder.finish();
    let take = take_of(&recorder);
    let path = home.join("usual").join("Voice 1.wav");
    let [part] = &take.parts[..] else {
        panic!("файл один: {:?}", take.parts);
    };
    assert_eq!((&part.path, part.is_rescued), (&path, false));
    assert_eq!((part.start, part.length), (MediaTime::ZERO, take.length));
    assert_eq!(take.length, test_support::seconds(2.0));
    assert_eq!(take.captured_at, captured);
    assert_eq!((take.interrupted, take.lost), (None, LostSound::default()));
    assert!(read_back(&path).loudness.loudness().is_some());
    assert!(!working(&home).exists());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_file_is_readable_while_it_is_still_being_written() {
    let home = scratch("crash");
    let recorder = started(&home, steady(3.5, Instant::now()));
    wait_for(&recorder, |_| recorder.peaks_after(0).len() == 175);
    let promised = || {
        let written = std::fs::read(working(&home)).unwrap();
        u32::from_le_bytes(written[52..56].try_into().unwrap())
    };
    let patience = Instant::now() + Duration::from_secs(10);
    // Громкость меряют кусками по четыре десятых секунды: короче секунды её могло бы и не быть.
    while promised() < RATE * 4 {
        assert!(
            Instant::now() < patience,
            "заголовок так и не обещает звука"
        );
        sleep(Duration::from_millis(5));
    }
    // Так файл выглядел бы, если бы редактор исчез прямо сейчас.
    let copy = home.join("copy.wav");
    std::fs::copy(working(&home), &copy).unwrap();
    assert!(read_back(&copy).loudness.loudness().is_some());
    // Папку убирают, когда поток записи дописал: брошенный `Recorder` его не ждёт, и файл появлялся в уже почти пустой папке.
    recorder.finish();
    take_of(&recorder);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn an_abandoned_recording_cleans_up_without_making_anyone_wait() {
    // Микрофон включается целую секунду, а запись уже отменили.
    let slow = |maker: FeedMaker| {
        sleep(Duration::from_secs(1));
        steady(1.0, Instant::now())(maker)
    };
    let home = scratch("abandoned");
    for drop_silently in [false, true] {
        let recorder = started(&home, slow);
        let asked = Instant::now();
        if drop_silently {
            drop(recorder);
        } else {
            recorder.abandon();
        }
        assert!(asked.elapsed() < Duration::from_millis(500));
        sleep(Duration::from_millis(1300));
        assert!(is_empty(&home.join("usual")));
    }
    // Уже пошла запись: файл исчезает вместе с ней. Дописан — тоже.
    for is_finished in [false, true] {
        let recorder = started(&home, steady(1.0, Instant::now()));
        wait_for(&recorder, |phase| *phase == RecordingPhase::Recording);
        assert!(working(&home).exists());
        if is_finished {
            recorder.finish();
            assert!(take_of(&recorder).parts[0].path.exists());
        }
        recorder.abandon();
        let patience = Instant::now() + Duration::from_secs(5);
        while !is_empty(&home.join("usual")) {
            assert!(Instant::now() < patience, "файл остался");
            sleep(Duration::from_millis(5));
        }
    }
    std::fs::remove_dir_all(home).unwrap();
}

/// Отменили, а под именем записи лежит уже чужой файл. Его не трогают.
#[test]
fn cancelling_removes_only_the_file_that_was_recorded() {
    let home = scratch("foreign");
    let recorder = started(&home, steady(1.0, Instant::now()));
    wait_for(&recorder, |phase| *phase == RecordingPhase::Recording);
    recorder.finish();
    let path = take_of(&recorder).parts[0].path.clone();
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, b"someone").unwrap();
    recorder.abandon();
    sleep(Duration::from_millis(300));
    assert_eq!(std::fs::read(&path).unwrap(), b"someone");
    std::fs::remove_dir_all(home).unwrap();
}

/// Карта не отпускает микрофон. Индикатор верит только ей: горит, пока устройство открыто. А ждать её никого не заставляют, и сказанное дописано до конца.
#[test]
fn the_light_is_on_until_the_card_lets_go() {
    struct Slow(#[expect(dead_code, reason = "держит источник включённым")] Feed);
    impl Drop for Slow {
        fn drop(&mut self) {
            sleep(Duration::from_secs(1));
        }
    }
    let home = scratch("left");
    let recorder = started(&home, |maker: FeedMaker| {
        let (feed, rate) = steady(1.0, Instant::now())(maker)?;
        Ok((Slow(feed), rate))
    });
    wait_for(&recorder, |phase| *phase == RecordingPhase::Recording);
    assert!(recorder.is_microphone_open());
    let shared = recorder.shared.clone();
    let asked = Instant::now();
    recorder.finish();
    assert!(
        recorder.is_microphone_open(),
        "велели закрыть — ещё не закрыли"
    );
    drop(recorder);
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
    // Файла ради закрытого устройства не ждут: оно отпустит ещё не скоро.
    assert!(shared.device.sign().is_lit());
    assert_eq!(take.length, test_support::seconds(1.0));
    assert!(take.parts[0].path.exists());
    std::fs::remove_dir_all(home).unwrap();
}

/// Запись отменили, а устройство ещё слушает. Индикатор об этом говорит до самого конца, а файл уходит, когда оно отпустит. Включаться оно может и после отмены.
#[test]
fn a_cancelled_recording_shows_the_light_until_the_card_lets_go() {
    /// Закрывается, только когда разрешат.
    struct Slow(
        #[expect(dead_code, reason = "держит источник включённым")] Feed,
        mpsc::Receiver<()>,
    );
    impl Drop for Slow {
        fn drop(&mut self) {
            let _ = self.1.recv();
        }
    }
    for is_opening in [true, false] {
        let home = scratch("cancelled");
        let (tell, told) = mpsc::channel::<()>();
        let (lets_go, may_go) = mpsc::channel::<()>();
        let (asks, asked) = mpsc::channel();
        let recorder = started(&home, move |maker: FeedMaker| {
            asks.send(()).unwrap();
            if is_opening {
                let _ = told.recv();
            }
            let (feed, rate) = steady(1.0, Instant::now())(maker)?;
            Ok((Slow(feed, may_go), rate))
        });
        let patience = Instant::now() + Duration::from_secs(10);
        // Ждут самой просьбы, а не знака: он горит и раньше неё, и отмени запись тогда — устройства не тронут вовсе.
        asked.recv_timeout(Duration::from_secs(10)).unwrap();
        if !is_opening {
            wait_for(&recorder, |phase| *phase == RecordingPhase::Recording);
        }
        recorder.abandon();
        assert!(recorder.is_microphone_open(), "отмену приняли за закрытие");
        drop(tell);
        sleep(Duration::from_millis(200));
        assert!(recorder.is_microphone_open(), "устройство ещё не отпустило");
        drop(lets_go);
        while recorder.is_microphone_open() {
            assert!(Instant::now() < patience, "микрофон остался открытым");
            sleep(Duration::from_millis(2));
        }
        wait_for(&recorder, is_over);
        assert!(is_empty(&home.join("usual")));
        assert_eq!(recorder.left(), Vec::<PathBuf>::new());
        std::fs::remove_dir_all(home).unwrap();
    }
}

/// Отменили, пока диск заводил файл. Потухший индикатор после этого не зажигается: до устройства дело не дойдёт.
#[test]
fn a_microphone_cancelled_before_it_opened_stays_closed() {
    struct Late(mpsc::Receiver<()>);
    impl Disk for Mutex<Late> {
        fn create(&self, path: &Path) -> io::Result<Box<dyn DiskFile>> {
            let _ = self.lock().unwrap().0.recv();
            RealDisk.create(path)
        }
    }
    let home = scratch("never-opened");
    let (tell, told) = mpsc::channel();
    let opened = Arc::new(AtomicBool::new(false));
    let own = Arc::clone(&opened);
    let open = move |maker: FeedMaker| {
        own.store(true, Ordering::Release);
        steady(1.0, Instant::now())(maker)
    };
    let disk = Arc::new(Mutex::new(Late(told)));
    let ways = (Cutoff::never(), silent_wake());
    let recorder = Recorder::start_with((folders(&home), disk), RULES, ways, open);
    recorder.abandon();
    assert!(!recorder.is_microphone_open());
    drop(tell);
    assert!(matches!(
        wait_for(&recorder, is_over),
        RecordingPhase::Failed(_)
    ));
    assert!(!opened.load(Ordering::Acquire), "микрофон включали зря");
    assert!(is_empty(&home.join("usual")));
    std::fs::remove_dir_all(home).unwrap();
}

/// Папку ищет поток записи: сколько бы диск ни думал, просивший свободен. Негде писать — микрофон и не включали.
#[test]
fn nothing_is_heard_while_there_is_nowhere_to_write() {
    struct Closed(mpsc::Receiver<()>);
    impl Disk for Mutex<Closed> {
        fn create(&self, _: &Path) -> io::Result<Box<dyn DiskFile>> {
            let _ = self.lock().unwrap().0.recv();
            Err(io::ErrorKind::ReadOnlyFilesystem.into())
        }
    }
    let home = scratch("nowhere");
    let (tell, told) = mpsc::channel();
    let opened = Arc::new(AtomicBool::new(false));
    let own = Arc::clone(&opened);
    let open = move |maker: FeedMaker| {
        own.store(true, Ordering::Release);
        steady(1.0, Instant::now())(maker)
    };
    let disk = Arc::new(Mutex::new(Closed(told)));
    let ways = (Cutoff::never(), silent_wake());
    let recorder = Recorder::start_with((folders(&home), disk), RULES, ways, open);
    assert_eq!(recorder.phase(), RecordingPhase::Opening);
    drop(tell);
    let phase = wait_for(&recorder, is_over);
    assert!(
        matches!(&phase, RecordingPhase::Failed(EngineError::Output { path, .. }) if *path == home.join("usual")),
        "{phase:?}"
    );
    assert!(!opened.load(Ordering::Acquire), "микрофон включали зря");
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn failures_leave_no_empty_files_and_keep_what_was_said() {
    let home = scratch("failures");
    let refused =
        |_: FeedMaker| -> Result<(Feed, u32)> { Err(EngineError::Microphone("занят".into())) };
    let recorder = started(&home, refused);
    let failed = RecordingPhase::Failed(EngineError::Microphone("занят".into()));
    assert_eq!(wait_for(&recorder, is_over), failed);
    assert!(is_empty(&home.join("usual")) && !recorder.is_microphone_open());

    let silent = |maker: FeedMaker| Ok((maker.feed(RATE, 1), RATE));
    let recorder = started(&home, silent);
    wait_for(&recorder, |phase| *phase == RecordingPhase::Recording);
    recorder.finish();
    assert!(matches!(
        wait_for(&recorder, is_over),
        RecordingPhase::Failed(EngineError::Microphone(_))
    ));
    assert!(is_empty(&home.join("usual")));

    // Микрофон выдернули на второй секунде: сказанное до этого цело, а сам он уже не горит.
    let unplugged = |maker: FeedMaker| {
        let gauge = maker.gauge.clone();
        let opened = steady(1.0, Instant::now())(maker);
        gauge.note_failure(EngineError::Microphone("отключён".into()));
        opened
    };
    let recorder = started(&home, unplugged);
    let take = take_of(&recorder);
    assert_eq!(take.length, test_support::seconds(1.0));
    assert!(take.interrupted.is_some() && !recorder.is_microphone_open());
    std::fs::remove_dir_all(home).unwrap();
}

/// Слушать запретили посреди записи: микрофон закрывается сам, никто не зовёт `finish`, а сказанное лежит в файле. Запретили на отсчёте — файла нет, и об этом тоже никого не просят.
#[test]
fn a_cutoff_closes_the_microphone_without_anyone_asking() {
    for lead_in in [Duration::ZERO, LONG] {
        let home = scratch("cutoff");
        let is_forbidden = Arc::new(AtomicBool::new(false));
        let own = Arc::clone(&is_forbidden);
        let cutoff = Cutoff::when(move || own.load(Ordering::Acquire));
        let place = (folders(&home), Arc::new(RealDisk) as Arc<dyn Disk>);
        let open = steady(1.0, Instant::now());
        let rules = RecordingRules { lead_in, ..RULES };
        let recorder = Recorder::start_with(place, rules, (cutoff, silent_wake()), open);
        wait_for(&recorder, |_| recorder.peaks_after(0).len() == 50);
        assert!(recorder.is_microphone_open());
        is_forbidden.store(true, Ordering::Release);
        if lead_in.is_zero() {
            let take = take_of(&recorder);
            assert_eq!(take.length, test_support::seconds(1.0));
        } else {
            let phase = wait_for(&recorder, is_over);
            assert!(matches!(phase, RecordingPhase::Failed(_)), "{phase:?}");
            assert!(is_empty(&home.join("usual")), "голос с отсчёта остался");
        }
        assert!(!recorder.is_microphone_open());
        std::fs::remove_dir_all(home).unwrap();
    }
}

/// Запретили раньше, чем дошли до устройства: его не открывают, и пустых файлов не остаётся.
#[test]
fn a_cutoff_that_came_first_leaves_the_device_shut() {
    let home = scratch("shut");
    let opened = Arc::new(AtomicBool::new(false));
    let own = Arc::clone(&opened);
    let open = move |maker: FeedMaker| {
        own.store(true, Ordering::Release);
        steady(1.0, Instant::now())(maker)
    };
    let place = (folders(&home), Arc::new(RealDisk) as Arc<dyn Disk>);
    let ways = (Cutoff::when(|| true), silent_wake());
    let recorder = Recorder::start_with(place, RULES, ways, open);
    let phase = wait_for(&recorder, is_over);
    assert!(matches!(phase, RecordingPhase::Failed(_)), "{phase:?}");
    assert!(
        !opened.load(Ordering::Acquire),
        "микрофон всё-таки включили"
    );
    assert!(is_empty(&home.join("usual")) && !recorder.is_microphone_open());
    std::fs::remove_dir_all(home).unwrap();
}

/// Включить разрешили, но до срока, а ждали дольше: сперва диска, потом самого устройства. Микрофон не слушает, и пустых файлов не остаётся.
#[test]
fn a_permission_that_grew_old_leaves_the_device_shut() {
    let waited = Duration::from_millis(60);
    for waits_for_device in [false, true] {
        let home = scratch("grew-old");
        let listened = Arc::new(AtomicBool::new(false));
        let own = Arc::clone(&listened);
        let open = move |maker: FeedMaker| {
            assert!(waits_for_device, "до устройства дойти не должно");
            std::thread::sleep(waited * 2);
            // Так и спрашивает настоящий микрофон: уже открытый, но ещё не пущенный.
            maker.may_listen()?;
            own.store(true, Ordering::Release);
            steady(1.0, Instant::now())(maker)
        };
        let now = Instant::now();
        let latest = if waits_for_device { now + waited } else { now };
        let place = (folders(&home), Arc::new(RealDisk) as Arc<dyn Disk>);
        let ways = (Cutoff::never().opens_by(latest), silent_wake());
        let recorder = Recorder::start_with(place, RULES, ways, open);
        let phase = wait_for(&recorder, is_over);
        let late = RecordingPhase::Failed(EngineError::MicrophoneLate);
        assert_eq!(phase, late, "{waits_for_device}");
        // Система ещё не ответила, и закрытым устройство до тех пор не называют.
        is_shut_at_last(&recorder);
        assert!(!listened.load(Ordering::Acquire));
        assert!(is_empty(&home.join("usual")));
        std::fs::remove_dir_all(home).unwrap();
    }
}

/// Запретили, пока устройство открывалось: слушать оно так и не начало.
#[test]
fn a_cutoff_while_the_device_opens_keeps_it_silent() {
    let home = scratch("cut-while-opening");
    let is_forbidden = Arc::new(AtomicBool::new(false));
    let (asks, forbids) = (Arc::clone(&is_forbidden), is_forbidden);
    let open = move |maker: FeedMaker| {
        forbids.store(true, Ordering::Release);
        maker.may_listen()?;
        steady(1.0, Instant::now())(maker)
    };
    let cutoff = Cutoff::when(move || asks.load(Ordering::Acquire));
    let place = (folders(&home), Arc::new(RealDisk) as Arc<dyn Disk>);
    let recorder = Recorder::start_with(place, RULES, (cutoff, silent_wake()), open);
    let phase = wait_for(&recorder, is_over);
    assert!(matches!(phase, RecordingPhase::Failed(_)), "{phase:?}");
    assert!(recorder.peaks_after(0).is_empty() && !recorder.is_microphone_open());
    assert!(is_empty(&home.join("usual")));
    std::fs::remove_dir_all(home).unwrap();
}

/// Карта сказала о пропуске раньше, чем отдала первый звук. Терять было ещё нечего, и запись идёт как обычно.
#[test]
fn a_skip_before_the_first_sound_does_not_cost_the_take() {
    let home = scratch("early-skip");
    let captured = Instant::now();
    let recorder = started(&home, move |maker: FeedMaker| {
        maker.gauge.note_skip();
        steady(2.0, captured)(maker)
    });
    wait_for(&recorder, |_| recorder.peaks_after(0).len() == 100);
    recorder.finish();
    let take = take_of(&recorder);
    assert_eq!(
        (take.length, take.lost),
        (test_support::seconds(2.0), LostSound::default())
    );
    assert_eq!(take.captured_at, captured);
    std::fs::remove_dir_all(home).unwrap();
}

fn feed(room: usize, channels: u16) -> (Feed, Heard, Arc<Gauge>) {
    let gauge = Arc::new(Gauge::default());
    let (feed, heard) = Feed::with_room(room, gauge.clone(), 1000, channels);
    (feed, heard, gauge)
}

fn received(heard: &mut Heard) -> Vec<f32> {
    std::iter::from_fn(|| heard.sound.pop().ok()).collect()
}

fn gaps(heard: &mut Heard) -> Vec<(u64, u64)> {
    let gaps = std::iter::from_fn(|| heard.gaps.pop().ok());
    gaps.map(|Gap { at, length }| (at, length)).collect()
}

#[test]
fn a_late_first_answer_does_not_shift_the_take() {
    let (mut feed, _heard, gauge) = feed(4000, 1);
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

/// Карта отдаёт звук не в тот миг, когда он прозвучал. Свою задержку она называет сама, и дубль начинается на столько раньше
/// вызова: устройство здесь подставное, а вызов — тот самый, что получает настоящее.
#[test]
fn the_delay_of_the_microphone_is_taken_off_the_start_of_the_take() {
    const DELAY: Duration = Duration::from_millis(250);
    let home = scratch("delayed");
    let (called, calls) = mpsc::channel();
    let recorder = started(&home, move |maker| {
        let mut callback = microphone::heard::<f32>(maker.feed(RATE, 1));
        let sounded = cpal::StreamInstant::new(1_000, 0);
        let info = cpal::InputCallbackInfo::new(cpal::InputStreamTimestamp {
            callback: sounded + DELAY,
            capture: sounded,
        });
        let before = Instant::now();
        callback(&[0.5; RATE as usize / 10], &info);
        called.send((before, Instant::now())).unwrap();
        Ok((callback, RATE))
    });
    let (before, after) = calls.recv_timeout(Duration::from_secs(10)).unwrap();
    wait_for(&recorder, |phase| *phase == RecordingPhase::Recording);
    recorder.finish();
    let take = take_of(&recorder);
    assert!(
        take.captured_at + DELAY >= before && take.captured_at + DELAY <= after,
        "начало дубля раньше вызова на {:?}, а задержка {DELAY:?}",
        before.saturating_duration_since(take.captured_at)
    );
    assert_eq!(
        take.length,
        MediaTime::from_samples(i64::from(RATE) / 10, RATE)
    );
    std::fs::remove_dir_all(home).unwrap();
}

/// О потерянном картой и не поместившемся в очередь сказано точно: где и сколько. Дальнейшее не съезжает.
#[test]
fn a_gap_is_told_with_its_exact_place_and_length() {
    let start = Instant::now();
    let at = |milliseconds| start + Duration::from_millis(milliseconds);
    let (mut feed, mut heard, gauge) = feed(8, 1);
    feed.accept(&[0.1f32; 2], at(0));
    gauge.note_skip();
    feed.accept(&[0.2f32; 2], at(5));
    assert_eq!(received(&mut heard), [0.1, 0.1, 0.2, 0.2]);
    assert_eq!((gaps(&mut heard), gauge.lost()), (vec![(2, 3)], 3));
    assert_eq!(gauge.started(), Some(start));

    feed.accept(&[0.3f32; 10], at(7));
    assert_eq!(
        (received(&mut heard), gaps(&mut heard)),
        (vec![0.3; 8], vec![])
    );
    feed.accept(&[0.4f32; 2], at(17));
    assert_eq!(received(&mut heard), [0.4, 0.4]);
    assert_eq!((gaps(&mut heard), gauge.lost()), (vec![(12, 2)], 5));

    // Звука после последней дыры не было: о ней говорит только общий счёт.
    feed.accept(&[0.5f32; 9], at(19));
    assert_eq!(
        (received(&mut heard), gaps(&mut heard)),
        (vec![0.5; 8], vec![])
    );
    assert_eq!((gauge.lost(), gauge.heard()), (6, 28));
    gauge.note_skip();
    // Последний кусок кончился бы к 28-й тысячной, а закрыли источник позже.
    sleep(Duration::from_millis(60));
    drop(feed);
    assert!(gauge.lost() > 6 && gauge.heard() == gauge.lost() + 22);
}

/// Приём закрывают одним движением со счётом: до него принято всё, после — ничего, и счёт больше не растёт.
#[test]
fn nothing_is_heard_once_the_feed_is_closed() {
    let start = Instant::now();
    let (mut feed, mut heard, gauge) = feed(8, 1);
    assert!(feed.accept(&[0.1f32; 3], start));
    assert_eq!(gauge.closes(), 3);
    assert!(!feed.accept(&[0.2f32; 3], start + Duration::from_millis(3)));
    assert_eq!((gauge.heard(), received(&mut heard)), (3, vec![0.1; 3]));
    // Закрыли раньше первого звука: начала у записи так и нет.
    let (mut late, _, gauge) = self::feed(8, 1);
    assert_eq!(gauge.closes(), 0);
    assert!(!late.accept(&[0.1f32; 3], start) && gauge.started().is_none());
}

#[test]
fn any_card_gives_one_channel() {
    let (mut feed, mut heard, _) = feed(8, 4);
    feed.accept(
        &[0.2f32, 0.6, 9.0, 9.0, f32::NAN, 0.0, 0.0, 0.0],
        Instant::now(),
    );
    assert_eq!(received(&mut heard), [0.4, 0.0]);
    let (mut feed, mut heard, _) = self::feed(8, 1);
    feed.accept(&[i16::MIN, 0, 16_384], Instant::now());
    assert_eq!(received(&mut heard), [-1.0, 0.0, 0.5]);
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

    let home = scratch("loop");
    let recorder = Recorder::start(folders(&home), RULES, Cutoff::never(), silent_wake());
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
    let take = take_of(&recorder);
    let columns = analysis::listen(&take.parts[0].path, 1000, |_| false).unwrap();
    std::fs::remove_dir_all(home).unwrap();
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

pub(super) fn shelf(home: &Path) -> Shelf {
    Shelf::new(folders(home), Arc::new(RealDisk))
}

pub(super) fn spoken(shelf: &Shelf, samples: &[f32]) -> Draft {
    let mut draft = shelf.begin_in(&shelf.folders()[0]).unwrap();
    draft.begin(1000).unwrap();
    draft.append(samples).unwrap();
    draft.finish().unwrap();
    draft
}

pub(super) fn sound_in(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap()[56..].to_vec()
}

/// Окно не спрашивает, дописан ли дубль: о каждой перемене говорит сама запись. Сперва закрыт микрофон, потом готов файл, и разбуженный видит это сразу.
#[test]
fn every_turn_of_a_recording_wakes_the_one_who_waits() {
    let home = scratch("woken");
    let recorder = Arc::new(OnceLock::<Recorder>::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let wake: Wake = Arc::new({
        let (recorder, seen) = (recorder.clone(), seen.clone());
        move || {
            // Первая новость могла опередить саму проверку.
            if let Some(recorder) = recorder.get() {
                let now = (is_over(&recorder.phase()), recorder.is_microphone_open());
                seen.lock().unwrap().push(now);
            }
        }
    });
    let place = (folders(&home), Arc::new(RealDisk) as Arc<_>);
    let source = steady(1.0, Instant::now());
    let started = Recorder::start_with(place, RULES, (Cutoff::never(), wake), source);
    let recorder = recorder.get_or_init(|| started);
    wait_for(recorder, |phase| *phase == RecordingPhase::Recording);
    recorder.finish();
    take_of(recorder);
    let patience = Instant::now() + Duration::from_secs(10);
    let closed_then_written = [(false, false), (true, false)];
    while !seen.lock().unwrap().ends_with(&closed_then_written) {
        assert!(Instant::now() < patience, "{:?}", seen.lock().unwrap());
        sleep(Duration::from_millis(2));
    }
    std::fs::remove_dir_all(home).unwrap();
}
