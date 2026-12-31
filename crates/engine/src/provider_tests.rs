//! Настоящие файлы проходят настоящий разбор: от запроса службы до события с результатом.
use super::*;
use crate::{media::MediaService, model::ids::MediaId};
use media_engine::test_support::{
    SlowFile, assert_color, counter, gpu, media, quadrants, read_texture,
};
use std::time::Instant;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

const PATIENCE: Duration = Duration::from_secs(20);

fn service() -> MediaService {
    let settings = ProviderSettings {
        still_duration: seconds(5.0),
    };
    let provider = EngineMediaProvider::new(gpu(), Arc::new(|| {}), settings).unwrap();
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
    let intent = MediaIntent::AnalyzeSource {
        path: media_path(path),
    };
    match ask(&mut service(), intent) {
        MediaEvent::SourceAnalyzed { report, .. } => report,
        other => panic!("{other:?}"),
    }
}

#[test]
fn silent_video_is_reported_without_sound() {
    let report = report(&counter());
    assert!(report.has_video() && !report.has_audio());
    assert_eq!(report.frame_size(), FrameSize::new(640, 360).ok());
    assert!((report.duration().as_secs_f64() - 6.0).abs() < 0.05);
}

/// Разбор файла с медленного диска отменили: следующий файл его не ждёт.
#[cfg(unix)]
#[test]
fn a_cancelled_analysis_does_not_hold_the_next_one() {
    let mut service = service();
    let slow = SlowFile::new("provider");
    let analyze = |path: &Path| MediaIntent::AnalyzeSource {
        path: media_path(path),
    };
    let dropped = service.submit(analyze(&slow.path()), MediaClock::ZERO);
    std::thread::sleep(Duration::from_millis(50));
    service.cancel(dropped.unwrap(), MediaClock::ZERO).unwrap();
    let began = Instant::now();
    let next = ask(&mut service, analyze(&counter()));
    assert!(
        matches!(next, MediaEvent::SourceAnalyzed { .. }),
        "{next:?}"
    );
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
fn waveform_follows_the_loudness_and_silent_video_has_none() {
    let steps = media(
        "loudness-steps.wav",
        "-f lavfi -i aevalsrc=if(lt(t\\,1)\\,0.1\\,0.8)*sin(2*PI*440*t):s=48000:d=2",
    );
    let range = TimeRange::new(Time::ZERO, seconds(2.0)).unwrap();
    let mut service = service();
    let intent = |path: &Path| MediaIntent::Waveform {
        source: source(path),
        range,
    };
    let MediaEvent::WaveformReady { waveform, .. } = ask(&mut service, intent(&steps)) else {
        panic!("ожидалась форма волны");
    };
    let peaks = waveform.peaks();
    // Одноканальный файл в стерео звучит на 3 дБ тише, и волна показывает то, что слышно.
    let heard = [50, 150].map(|index| peaks[index].max() * std::f32::consts::SQRT_2);
    assert!((heard[0] - 0.1).abs() < 0.02 && (heard[1] - 0.8).abs() < 0.02);
    assert!(matches!(
        ask(&mut service, intent(&counter())),
        MediaEvent::Failed { .. }
    ));
}

#[test]
fn missing_and_broken_files_name_the_reason() {
    let mut service = service();
    let missing = MediaIntent::AnalyzeSource {
        path: MediaPath::new("/no/such/file.mp4").unwrap(),
    };
    assert!(matches!(
        ask(&mut service, missing),
        MediaEvent::Failed {
            error: MediaFailure::SourceMissing,
            ..
        }
    ));
    let broken = MediaIntent::AnalyzeSource {
        path: media_path(Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/Cargo.toml"
        ))),
    };
    assert!(matches!(
        ask(&mut service, broken),
        MediaEvent::Failed {
            error: MediaFailure::DecodeFailed,
            ..
        }
    ));
}
