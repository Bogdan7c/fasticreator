//! Экспорт глазами журнала: чем кончился, сколько кадров успел записать и кто его держал. Рисует и сводит он
//! по-настоящему, а картинку в файл кладёт готовую: видеоблок проверкам недоступен. Отдельная программа: журнал у
//! процесса один на всех.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use media_engine::{
    error::Result,
    export::{
        Container, ExportErrand, ExportSettings, SoundTrack, VideoCodec,
        stand::export_with_ready_picture,
    },
    test_support::*,
    timeline::*,
};
use recorder::{FlightRecorder, Story};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use trace::{Causes, Id, JobId, Level, OperationId};

/// Кадров в проверочном файле.
const FRAMES: u32 = 12;
const FRAME_RATE: f64 = 30.0;

/// Экспортирует монтаж и отдаёт номер работы, под которым о нём рассказано. `after_frame` слышит, сколько кадров готово.
fn exported(
    name: &str,
    montage: &Timeline,
    mut after_frame: impl FnMut(u32, &AtomicBool),
) -> (JobId, PathBuf, Result<()>) {
    let path = std::env::temp_dir().join(format!("fasticreator-{name}-{}.mkv", std::process::id()));
    let settings = ExportSettings {
        publishing: Default::default(),
        path: path.clone(),
        range: range(0.0, f64::from(FRAMES) / FRAME_RATE),
        size: CANVAS,
        frame_rate: montage.frame_rate,
        container: Container::Mkv,
        codec: VideoCodec::Hevc,
        video_bit_rate: 1_000_000,
        sound: SoundTrack::Aac { bit_rate: 128_000 },
    };
    let job = JobId::fresh();
    let errand = ExportErrand {
        job: Some(job),
        causes: Causes::UNKNOWN.with(OperationId::new(41)),
    };
    let cancel = AtomicBool::new(false);
    let mut done = 0;
    let outcome =
        export_with_ready_picture(errand, &gpu(), montage, &settings, &cancel, &mut |_| {
            done += 1;
            after_frame(done, &cancel);
        });
    (job, path, outcome)
}

fn story(flight: &FlightRecorder) -> Story {
    let story = flight.remembered(Duration::from_secs(600)).unwrap();
    check_against_the_document(&story);
    story
}

/// Что рассказано об этом экспорте целиком: событие и его числа.
fn told(story: &Story, job: JobId) -> Vec<(&str, Vec<i64>)> {
    let entries = story.entries().iter().filter(|entry| entry.is_about(job));
    let events = entries.filter(|entry| entry.name() != "export.frame");
    events
        .map(|entry| {
            let names = ["frames", "code"].into_iter();
            let known = names.filter(|name| entry.value(name).is_some());
            (entry.name(), known.map(|name| whole(entry, name)).collect())
        })
        .collect()
}

#[test]
fn the_journal_knows_how_an_export_ended_and_who_held_it() {
    let flight = black_box(Level::Telemetry);
    the_slow_clip_is_named_and_not_its_wrapper(&flight);
    a_stopped_export_is_not_a_failed_one(&flight);
    a_broken_file_fails_it_halfway(&flight);
}

/// Кадр файла держал звук одного клипа. Виноват он, а не весь звук кадра и не сам кадр.
fn the_slow_clip_is_named_and_not_its_wrapper(flight: &FlightRecorder) {
    let tone = media(
        "story-tone.wav",
        "-f lavfi -i sine=f=300:r=48000:d=6 -ac 2 -c:a pcm_s16le",
    );
    let mut sleepy = audio_clip(9, tone, 0.0, 6.0, 0.0);
    sleepy.style = Arc::new(Sleepy::heard(0.1));
    let mut montage = montage(vec![plain(1, 0.0, 6.0)]);
    montage.audio_clips = vec![sleepy];
    let (job, path, outcome) = exported("finished", &montage, |_, _| {});
    outcome.unwrap();
    assert!(path.metadata().unwrap().len() > 0, "файл настоящий");
    std::fs::remove_file(path).unwrap();

    let story = story(flight);
    let frames = i64::from(FRAMES);
    let expected = [
        ("export.started", vec![frames]),
        ("export.finished", vec![frames]),
    ];
    assert_eq!(told(&story, job), expected);
    let started = named(&story, "export.started").find(|entry| entry.is_about(job));
    assert!(
        started
            .unwrap()
            .causes()
            .eq([Id::from(OperationId::new(41))])
    );

    // Число названо в начале отрезка, у конца его нет.
    let begun = named(&story, "export.frame").filter(|entry| entry.value("index").is_some());
    let begun: Vec<_> = begun.filter(|entry| entry.is_about(job)).collect();
    let indices = begun.iter().map(|entry| whole(entry, "index"));
    assert!(indices.eq(0..frames));
    let slowest = begun
        .iter()
        .map(|entry| frame_of(entry))
        .max_by_key(|frame| {
            let lived = story.explain(*frame).lived.unwrap();
            lived.to.nanoseconds() - lived.from.nanoseconds()
        });
    let explanation = story.explain(slowest.unwrap());
    let guilty = assert_guilty(&explanation, "sound.clip");
    assert_eq!(whole(guilty, "clip"), 9);
}

fn a_stopped_export_is_not_a_failed_one(flight: &FlightRecorder) {
    let stopped = montage(vec![plain(1, 0.0, 6.0)]);
    let (job, path, outcome) = exported("cancelled", &stopped, |done, cancel| {
        cancel.store(done == 3, Ordering::Relaxed);
    });
    assert!(outcome.is_err() && !path.exists());
    let expected = [
        ("export.started", vec![i64::from(FRAMES)]),
        ("export.cancelled", vec![3]),
    ];
    assert_eq!(told(&story(flight), job), expected);
}

fn a_broken_file_fails_it_halfway(flight: &FlightRecorder) {
    let broken =
        std::env::temp_dir().join(format!("fasticreator-broken-{}.mkv", std::process::id()));
    std::fs::write(&broken, "это не видео").unwrap();
    let after = 5.0 / FRAME_RATE;
    let mut unreadable = footage(7, broken.clone(), 0.0, 1.0);
    unreadable.range = range(after, 6.0);
    let montage = montage(vec![plain(1, 0.0, after), unreadable]);
    let (job, path, outcome) = exported("failed", &montage, |_, _| {});
    std::fs::remove_file(broken).unwrap();
    assert!(outcome.is_err() && !path.exists());
    let expected = [
        ("export.started", vec![i64::from(FRAMES)]),
        // Пять кадров записано, а шестой открыть не вышло: код 2.
        ("export.failed", vec![5, 2]),
    ];
    assert_eq!(told(&story(flight), job), expected);
}
