//! Экспорт проверяется чтением готового файла тем же движком.
use super::*;
use crate::{analysis, render::LayerIssue, test_support::*, timeline::*};
use std::sync::Arc;

fn folder(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("fasticreator-export-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn settings(path: PathBuf, codec: VideoCodec, container: Container) -> ExportSettings {
    ExportSettings {
        publishing: Default::default(),
        path,
        range: range(0.5, 1.5),
        size: PixelSize {
            width: 1280,
            height: 720,
        },
        frame_rate: FrameRate {
            numerator: 30,
            denominator: 1,
        },
        container,
        codec,
        video_bit_rate: 12_000_000,
        sound: SoundTrack::Aac { bit_rate: 192_000 },
    }
}

/// Картинка с четвертями и щелчок ровно на 1.0 секунде монтажа.
fn project() -> Timeline {
    let click = media(
        "export-click.wav",
        "-f lavfi -i aevalsrc=if(between(t\\,1\\,1.05)\\,0.8*sin(2*PI*1000*t)):s=48000:d=2 -ac 2 -c:a pcm_f32le",
    );
    let mut timeline = timeline(vec![vec![clip(
        1,
        VisualContent::Media(segment(quadrants(), 0.0)),
        VisualStyle::default(),
    )]]);
    timeline.audio_clips = vec![AudioClip {
        height: 0,
        id: 2,
        range: range(0.0, 2.0),
        tail: MediaTime::ZERO,
        segment: segment(click, 0.0),
        style: Arc::new(FixedStyle(VisualStyle::default(), 1.0)),
        effects: Effects::default(),
        fade_in: MediaTime::ZERO,
        fade_out: MediaTime::ZERO,
        cleaning: None,
    }];
    timeline
}

#[test]
#[ignore = "подвешивает видеоблок Radeon 780M, см. модуль export"]
fn exported_file_plays_back_with_same_picture_and_sound() {
    let folder = folder("formats");
    for (codec, container, name) in [
        (VideoCodec::H264, Container::Mp4, "h264.mp4"),
        (VideoCodec::Hevc, Container::Mov, "hevc.mov"),
        (VideoCodec::H264, Container::Mkv, "h264.mkv"),
    ] {
        let settings = settings(folder.join(name), codec, container);
        let mut last = 0.0;
        export(
            &gpu(),
            &project(),
            &settings,
            &AtomicBool::new(false),
            &mut |done| {
                assert!(done > last);
                last = done;
            },
        )
        .unwrap();
        assert_eq!(last, 1.0);

        let info = analysis::probe(&settings.path).unwrap();
        assert_eq!(
            info.video.as_ref().unwrap().display_size,
            settings.size,
            "{name}"
        );
        let duration = info.duration.unwrap().as_secs_f64();
        assert!((duration - 1.0).abs() < 0.06, "{name}: {duration} с");

        let mut result = timeline(vec![vec![clip(
            1,
            VisualContent::Media(segment(settings.path.clone(), 0.0)),
            VisualStyle::default(),
        )]]);
        let frame = FrameRenderer::new(gpu(), crate::render::RenderPace::Offline)
            .render(&result, seconds(0.5), CANVAS)
            .unwrap();
        assert_eq!(frame.issues, Vec::<LayerIssue>::new(), "{name}");
        let pixels = read_pixels(&frame);
        assert_color(pixels.at(0.25, 0.25), [255, 0, 0]);
        assert_color(pixels.at(0.75, 0.25), [0, 255, 0]);
        assert_color(pixels.at(0.25, 0.75), [0, 0, 255]);
        assert_color(pixels.at(0.75, 0.75), [255, 255, 255]);

        // Файл начинается с 0.5 с монтажа, значит щелчок в нём на 0.5 с.
        result.audio_clips = project().audio_clips;
        result.audio_clips[0].segment = segment(settings.path.clone(), 0.0);
        result.audio_clips[0].range = range(0.0, 1.0);
        let mut heard = vec![0.0; 48_000 * 2];
        assert_eq!(
            AudioMixer::new().mix(&result, result.audio, 0, &mut heard),
            vec![]
        );
        let onset = heard
            .iter()
            .step_by(2)
            .position(|sample| sample.abs() > 0.3)
            .unwrap();
        let onset = onset as f64 / 48_000.0;
        assert!((onset - 0.5).abs() < 0.004, "{name}: щелчок в {onset}");
    }
    assert_eq!(
        std::fs::read_dir(&folder).unwrap().count(),
        3,
        "остались временные файлы"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
#[ignore = "подвешивает видеоблок Radeon 780M, см. модуль export"]
fn every_exported_frame_is_its_own_moment() {
    let folder = folder("frames");
    let mut long = clip(
        1,
        VisualContent::Media(segment(counter(), 0.0)),
        VisualStyle::default(),
    );
    long.range = range(0.0, 6.0);
    let mut settings = settings(folder.join("counter.mp4"), VideoCodec::H264, Container::Mp4);
    settings.range = range(1.0, 2.0);
    settings.sound = SoundTrack::None;
    export(
        &gpu(),
        &timeline(vec![vec![long]]),
        &settings,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    let result = timeline(vec![vec![clip(
        1,
        VisualContent::Media(segment(settings.path.clone(), 0.0)),
        VisualStyle::default(),
    )]]);
    let mut renderer = FrameRenderer::new(gpu(), crate::render::RenderPace::Offline);
    for index in 0..30 {
        let at = seconds((f64::from(index) + 0.5) / 30.0);
        let frame = renderer.render(&result, at, CANVAS).unwrap();
        let actual = f64::from(read_pixels(&frame).at(0.5, 0.5)[0]);
        let expected = counter_gray(30 + index);
        assert!(
            (actual - expected).abs() < 8.0,
            "кадр {index}: {actual} вместо {expected}"
        );
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
#[ignore = "подвешивает видеоблок Radeon 780M, см. модуль export"]
fn cancel_and_failure_keep_the_previous_file() {
    let folder = folder("cancel");
    let path = folder.join("movie.mp4");
    std::fs::write(&path, "прежний файл").unwrap();
    let settings = settings(path.clone(), VideoCodec::H264, Container::Mp4);
    let cancel = AtomicBool::new(false);
    let result = export(&gpu(), &project(), &settings, &cancel, &mut |done| {
        if done > 0.3 {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!(result, Err(EngineError::Cancelled));

    let lost = PathBuf::from("/nonexistent/lost.mp4");
    let mut broken = project();
    broken.visual_tracks[0].clips[0].content = VisualContent::Media(segment(lost.clone(), 0.0));
    let run = |timeline: &Timeline, settings: &ExportSettings| {
        export(
            &gpu(),
            timeline,
            settings,
            &AtomicBool::new(false),
            &mut |_| {},
        )
    };
    assert_eq!(
        run(&broken, &settings),
        Err(EngineError::SourceMissing(lost))
    );
    broken.visual_tracks[0].clips[0].content = VisualContent::Missing;
    assert!(matches!(
        run(&broken, &settings),
        Err(EngineError::InvalidRequest(_))
    ));
    let mut odd = settings.clone();
    odd.size.width = 1279;
    assert!(matches!(
        run(&project(), &odd),
        Err(EngineError::InvalidRequest(_))
    ));

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "прежний файл");
    assert_eq!(
        std::fs::read_dir(&folder).unwrap().count(),
        1,
        "остались временные файлы"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

/// Занятое место и пропавшую папку видно без видеокарты и без кодера, а сама проверка ничего после себя не оставляет.
#[test]
fn a_place_is_checked_before_any_encoder() {
    let folder = folder("place");
    let path = folder.join("movie.mp4");
    let mut settings = settings(path.clone(), VideoCodec::H264, Container::Mp4);
    let check =
        |settings: &ExportSettings| ExportCoder::check_destination(&Default::default(), settings);
    assert_eq!(check(&settings), Ok(()));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);

    std::fs::write(&path, "прежний файл").unwrap();
    settings.publishing.if_taken = IfTaken::Refuse;
    assert_eq!(check(&settings), Err(EngineError::PlaceTaken(path.clone())));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "прежний файл");

    settings.path = folder.join("missing").join("movie.mp4");
    assert!(matches!(check(&settings), Err(EngineError::Output { .. })));
    std::fs::remove_dir_all(folder).unwrap();
}
