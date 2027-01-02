//! Настоящие файлы проходят настоящий разбор: от запроса службы до события с результатом.
use super::*;
use crate::{
    media::MediaService,
    model::{
        ids::MediaId,
        knowledge::Knowledge,
        media::{MediaSourceSpec, MediaStreams},
        project::{Place, Project},
    },
    test_support::DirectEdits as _,
};
use document::editor::{EditorCommand, Rehearsal};
use media_engine::test_support::{
    SlowFile, assert_color, counter, gpu, media, quadrants, read_texture, replace_file,
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

const PATIENCE: Duration = Duration::from_secs(20);

fn service() -> MediaService {
    let provider = EngineMediaProvider::new(gpu(), Arc::new(|| {})).unwrap();
    MediaService::new(Box::new(provider))
}

fn ask(service: &mut MediaService, intent: MediaIntent) -> MediaEvent {
    let clock = MediaClock::ZERO;
    let request = service.submit(intent, clock).unwrap();
    let deadline = Instant::now() + PATIENCE;
    let mut events = Vec::new();
    while Instant::now() < deadline {
        service.pump_into(clock, &mut events);
        if let Some(index) = events.iter().position(|event| event.request() == request) {
            return events.swap_remove(index);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("движок не ответил");
}

fn media_path(path: &Path) -> MediaPath {
    MediaPath::new(path.to_str().unwrap()).unwrap()
}

fn source(path: &Path) -> ResolvedMediaSource {
    ResolvedMediaSource::new(MediaId::from_value(1)).with_asset_path(media_path(path))
}

fn report(path: &Path) -> SourceReport {
    examine(&media_path(path), seconds(5.0)).unwrap()
}

#[test]
fn silent_video_is_reported_without_sound() {
    let report = report(&counter());
    assert!(report.has_video() && !report.has_audio());
    assert_eq!(report.frame_size(), FrameSize::new(640, 360).ok());
    assert!((report.duration().as_secs_f64() - 6.0).abs() < 0.05);
}

/// Поток миниатюр упал, пока ответа ждали. Ждущему отказывают один раз: закрытый канал — не «ещё не готово».
#[test]
fn a_fallen_thread_leaves_nobody_waiting() {
    let awaited = RequestId::of_test(7);
    let mut provider = EngineMediaProvider {
        thumbnails: mpsc::channel().0,
        results: mpsc::channel().1,
        reading: Reading::default(),
        active: HashMap::from([(awaited, Arc::default())]),
        immediate: Vec::new(),
        wake: Arc::new(|| {}),
    };
    let mut told = Vec::new();
    provider.drain(MediaClock::ZERO, &mut told);
    provider.drain(MediaClock::ZERO, &mut told);
    let refused = MediaEvent::Failed {
        request: awaited,
        error: MediaFailure::ProviderUnavailable,
    };
    assert_eq!(told, [refused]);
}

/// Чтение файла с медленного диска бросили: следующий файл его не ждёт.
#[cfg(unix)]
#[test]
fn a_cancelled_analysis_does_not_hold_the_next_one() {
    let slow = SlowFile::new("provider");
    let is_dropped = Arc::new(AtomicBool::new(false));
    let dropping = Arc::clone(&is_dropped);
    let cancel = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        dropping.store(true, Ordering::Relaxed);
    });
    let began = Instant::now();
    let dropped = examine_until(&media_path(&slow.path()), seconds(5.0), move || {
        is_dropped.load(Ordering::Relaxed)
    });
    cancel.join().unwrap();
    assert!(
        matches!(dropped, Err(EngineError::Cancelled)),
        "{dropped:?}"
    );
    assert!(report(&counter()).has_video());
    assert!(began.elapsed() < PATIENCE / 4);
}

#[test]
fn song_with_cover_art_is_sound_only() {
    let song = media(
        "song-with-cover.mp3",
        "-f lavfi -i sine=duration=1 -f lavfi -i color=red:s=64x64:d=0.04 -map 0 -map 1 \
-c:v mjpeg -disposition:v attached_pic",
    );
    let report = report(&song);
    assert!(report.has_audio() && !report.has_video());
    assert_eq!(report.frame_size(), None);
}

#[test]
fn still_picture_gets_the_configured_duration() {
    let picture = media(
        "still.png",
        "-f lavfi -i color=blue:s=80x60 -frames:v 1 -update 1",
    );
    let report = report(&picture);
    assert!(report.has_video() && !report.has_audio());
    assert_eq!(report.duration(), seconds(5.0));
}

#[test]
fn thumbnail_arrives_as_a_texture_of_the_requested_size() {
    let intent = MediaIntent::Thumbnail {
        source: source(&quadrants()),
        at: Time::ZERO,
        size: FrameSize::new(160, 90).unwrap(),
    };
    let MediaEvent::FrameReady {
        frame: FramePicture::Gpu(texture),
        ..
    } = ask(&mut service(), intent)
    else {
        panic!("миниатюра должна остаться в видеопамяти");
    };
    assert_eq!((texture.width(), texture.height()), (160, 90));
    let pixels = read_texture(&texture);
    assert_color(pixels.at(0.25, 0.25), [255, 0, 0]);
    assert_color(pixels.at(0.75, 0.25), [0, 255, 0]);
}

/// Окно свернули посреди чтения, и ответа никто не забирает. О том, что файл дочитан, узнают и без этого: иначе работа впрок ждала бы окна.
#[cfg(unix)]
#[test]
fn the_end_of_reading_is_known_before_the_answer_is_taken() {
    let provider = EngineMediaProvider::new(gpu(), Arc::new(|| {})).unwrap();
    let reading = provider.reading();
    let mut service = MediaService::new(Box::new(provider));
    assert!(!reading.is_going_on());
    let slow = SlowFile::new("reading");
    let intent = MediaIntent::Thumbnail {
        source: source(&slow.path()),
        at: Time::ZERO,
        size: FrameSize::new(160, 90).unwrap(),
    };
    let request = service.submit(intent, MediaClock::ZERO).unwrap();
    slow.wait_for_reader();
    assert!(reading.is_going_on());
    // Файл кончился, и картинки в нём не оказалось.
    drop(slow);
    let deadline = Instant::now() + PATIENCE;
    while reading.is_going_on() {
        assert!(Instant::now() < deadline, "чтение не кончилось");
        std::thread::sleep(Duration::from_millis(2));
    }
    let mut events = Vec::new();
    service.pump_into(MediaClock::ZERO, &mut events);
    assert!(
        matches!(&events[..], [MediaEvent::Failed { request: own, .. }] if *own == request),
        "{events:?}"
    );
}

/// Ролик переписали под прежним именем, а исполнитель держит прежний открытым: карточка всё равно показывает новый.
#[test]
fn a_rewritten_film_gets_a_new_thumbnail() {
    let filmed = |color: &str| {
        media(
            &format!("{color}-card.mkv"),
            &format!("-f lavfi -i color={color}:s=64x36:r=30:d=1 -c:v ffv1 -color_range tv"),
        )
    };
    let name = format!("{}-rewritten.mkv", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::copy(filmed("red"), &path).unwrap();
    let mut film = Project::new(Default::default());
    let streams = MediaStreams::only(MediaKind::Video);
    let spec = MediaSourceSpec::new("film", streams, seconds(1.0));
    let media = film
        .add_source(spec.with_path(path.to_str().unwrap()))
        .unwrap();
    let mut service = service();
    let mut shown = |film: &Project| {
        let content = film.media_source(media).unwrap().content_key();
        let source = ResolvedMediaSource::of_content(content);
        let intent = MediaIntent::Thumbnail {
            source: source.with_asset_path(media_path(&path)),
            at: Time::ZERO,
            size: FrameSize::new(64, 36).unwrap(),
        };
        match ask(&mut service, intent) {
            MediaEvent::FrameReady {
                frame: FramePicture::Gpu(texture),
                ..
            } => read_texture(&texture).at(0.5, 0.5),
            other => panic!("нет миниатюры: {other:?}"),
        }
    };
    let red = shown(&film);
    assert!(red[0] > 200 && red[2] < 50, "{red:?}");
    replace_file(&path, &filmed("blue"));
    let renew = EditorCommand::RenewMediaSource { media, found: None };
    let (place, known) = (Place::MAIN, Knowledge::default());
    let renewed = Rehearsal::of(&film, place, vec![renew], &known).into_document();
    let blue = shown(&renewed);
    assert!(blue[2] > 200 && blue[0] < 50, "{blue:?}");
    std::fs::remove_file(path).unwrap();
}

/// Серая съёмка проявляется и в миниатюре: карточка обещает то же, что покажет монтаж.
#[test]
fn a_thumbnail_is_developed_with_the_profile_of_the_file() {
    let gray = media(
        "log-gray.mkv",
        "-f lavfi -i color=0x6b6b6b:s=64x36:r=30:d=1,format=yuv422p10le -c:v ffv1 -color_range tv",
    );
    let mut service = service();
    let mut shown = |color: SourceColor| {
        let intent = MediaIntent::Thumbnail {
            source: source(&gray).with_color(color),
            at: Time::ZERO,
            size: FrameSize::new(64, 36).unwrap(),
        };
        let MediaEvent::FrameReady {
            frame: FramePicture::Gpu(texture),
            ..
        } = ask(&mut service, intent)
        else {
            panic!("нет миниатюры");
        };
        read_texture(&texture).at(0.5, 0.5)[1]
    };
    // 41 % в S-Log3 — это средне-серый: на экране он не меняется, а тёмное и светлое расходятся.
    let as_recorded = shown(SourceColor::AsRecorded);
    let developed = shown(SourceColor::Profile(color::Profile::LogC3));
    assert!(as_recorded.abs_diff(107) <= 2, "{as_recorded}");
    assert!(developed > as_recorded, "{developed}");
    let darker = shown(SourceColor::Profile(color::Profile::AppleLog));
    assert!(darker < as_recorded, "{darker}");
}

/// Камера сама назвала Log: файл приходит в проект уже с профилем.
#[test]
fn a_profile_named_by_the_camera_comes_with_the_file() {
    let mut bytes = std::fs::read(counter()).unwrap();
    let note = "<Item name=\"CaptureGammaEquation\" value=\"s-log3-cine\"/>";
    bytes.extend((note.len() as u32 + 8).to_be_bytes());
    bytes.extend(b"meta");
    bytes.extend(note.as_bytes());
    let path = std::env::temp_dir().join(format!("{}-camera.mp4", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let marked = report(&path).color();
    std::fs::remove_file(path).unwrap();
    assert_eq!(marked, SourceColor::Profile(color::Profile::SLog3Cine));
    assert_eq!(report(&counter()).color(), SourceColor::AsRecorded);
}

#[test]
fn missing_and_broken_files_name_the_reason() {
    let absent = MediaPath::new("/no/such/file.mp4").unwrap();
    let not_media = media_path(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/Cargo.toml"
    )));
    let missing = examine(&absent, seconds(5.0));
    assert!(
        matches!(missing, Err(EngineError::SourceMissing(_))),
        "{missing:?}"
    );
    let broken = examine(&not_media, seconds(5.0));
    assert!(
        matches!(&broken, Err(error) if !matches!(error, EngineError::SourceMissing(_))),
        "{broken:?}"
    );
    // Та же причина доходит из очереди миниатюр до интерфейса.
    let mut service = service();
    let mut failure = |source: ResolvedMediaSource| {
        let intent = MediaIntent::Thumbnail {
            source,
            at: Time::ZERO,
            size: FrameSize::new(64, 36).unwrap(),
        };
        match ask(&mut service, intent) {
            MediaEvent::Failed { error, .. } => error,
            other => panic!("{other:?}"),
        }
    };
    let without_file = ResolvedMediaSource::new(MediaId::from_value(1));
    assert_eq!(failure(without_file), MediaFailure::SourceMissing);
    let broken = ResolvedMediaSource::new(MediaId::from_value(2)).with_asset_path(not_media);
    assert_eq!(failure(broken), MediaFailure::DecodeFailed);
}

/// Служба, которой отвечает `work`, и побудки, которые она раздала.
fn served_by(
    work: impl FnOnce(mpsc::Receiver<Job>, &Replies) + Send + 'static,
) -> (MediaService, mpsc::Receiver<()>) {
    let (wake, woken) = mpsc::channel();
    let wake = Arc::new(move || {
        // Проверка кончилась раньше потока.
        let _ = wake.send(());
    });
    let provider = EngineMediaProvider::served_by(wake, work).unwrap();
    (MediaService::new(Box::new(provider)), woken)
}

fn any_picture() -> MediaIntent {
    MediaIntent::Thumbnail {
        source: ResolvedMediaSource::new(MediaId::from_value(1)),
        at: Time::ZERO,
        size: FrameSize::new(16, 9).unwrap(),
    }
}

/// Спит, пока не разбудят, и только тогда смотрит, что пришло. Так живёт окно.
fn told_when_woken(service: &mut MediaService, woken: &mpsc::Receiver<()>) -> Vec<MediaEvent> {
    let mut told = Vec::new();
    while told.is_empty() {
        woken
            .recv_timeout(PATIENCE)
            .expect("событие есть, а окно не разбудили");
        service.pump_into(MediaClock::ZERO, &mut told);
    }
    told
}

fn why(event: &MediaEvent) -> Option<(RequestId, MediaFailure)> {
    match event {
        MediaEvent::Failed { request, error } => Some((*request, *error)),
        _ => None,
    }
}

/// Просьбу отменили, а поток о ней ещё и не слышал: об отмене окно узнаёт не от него.
#[test]
fn a_cancelled_request_wakes_the_window() {
    let (release, is_released) = mpsc::channel::<()>();
    let (mut service, woken) = served_by(move |jobs, _| {
        // Поток занят другим до самого конца.
        let _ = is_released.recv();
        drop(jobs);
    });
    let request = service.submit(any_picture(), MediaClock::ZERO).unwrap();
    assert!(woken.try_recv().is_err(), "ещё ничего не случилось");
    service
        .cancel_out_of_view(request, MediaClock::ZERO)
        .unwrap();
    let told = told_when_woken(&mut service, &woken);
    assert!(matches!(told[..], [MediaEvent::Cancelled { request: own, .. }] if own == request));
    drop(release);
}

/// Файл, на котором разбор падает, остаётся без картинки. Остальные — нет.
#[test]
fn a_file_that_crashes_the_reader_does_not_stop_the_rest() {
    let (mut service, woken) = served_by(|jobs, replies| {
        for (turn, job) in jobs.iter().enumerate() {
            let ended = replies.answer(&job, || match turn {
                0 => std::panic::resume_unwind(Box::new("файл уронил разбор")),
                _ => Err(EngineError::SourceMissing(Default::default())),
            });
            assert!((ended == Ended::Fallen) == (turn == 0));
        }
    });
    for wanted in [MediaFailure::DecodeFailed, MediaFailure::SourceMissing] {
        let request = service.submit(any_picture(), MediaClock::ZERO).unwrap();
        let told = told_when_woken(&mut service, &woken);
        assert_eq!(
            told.iter().map(why).collect::<Vec<_>>(),
            [Some((request, wanted))]
        );
    }
}

/// Потока не стало посреди дела. Ждать нечего ни тем, кого он уже взял, ни тем, кто придёт после.
#[test]
fn a_reader_that_is_gone_ends_every_wait() {
    let (go, may_fall) = mpsc::channel::<()>();
    let (mut service, woken) = served_by(move |jobs, _| {
        let _held = jobs.recv();
        let _ = may_fall.recv();
        std::panic::resume_unwind(Box::new("поток упал"));
    });
    let clock = MediaClock::ZERO;
    let mut asked = [(), ()].map(|()| service.submit(any_picture(), clock).unwrap());
    go.send(()).unwrap();
    let mut told: Vec<_> = told_when_woken(&mut service, &woken)
        .iter()
        .map(|event| why(event).unwrap())
        .collect();
    told.sort_by_key(|(request, _)| *request);
    asked.sort();
    assert_eq!(
        told,
        asked.map(|request| (request, MediaFailure::ProviderUnavailable))
    );
    while woken.try_recv().is_ok() {}
    let late = service.submit(any_picture(), clock).unwrap();
    let told = told_when_woken(&mut service, &woken);
    assert_eq!(
        why(&told[0]),
        Some((late, MediaFailure::ProviderUnavailable))
    );
    assert!(service.is_idle());
}
