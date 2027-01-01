//! Ролик с инструментами, каким его пишет помощник: из заказа окна — в файл, а из файла — обратно в отсчёты.
use super::{super::queue::ExportQueue, super::request::tests::request, *};
use crate::{
    export::fake,
    music_tests::{clip_named, heard, loudest, opened, timeline as reference},
    test_support::TempDir,
};
use media_engine::{
    export::stand::export_with_ready_picture,
    films::FilmStyle,
    test_support::{audio_clip, gpu},
};
use serde_json::json;

const SECONDS: f64 = 2.0;

/// Насколько `sound` похож на `expected`: единица — тот же самый. Сжатие с потерями меняет отсчёты, но не звук.
fn likeness(sound: &[f32], expected: &[f32]) -> f64 {
    let product = |one: &[f32], other: &[f32]| -> f64 {
        let pairs = one.iter().zip(other);
        pairs
            .map(|(one, other)| f64::from(*one) * f64::from(*other))
            .sum()
    };
    product(sound, expected) / (product(sound, sound) * product(expected, expected)).sqrt()
}

/// Окно, помощник с видеокартой и готовый файл звучат одинаково, а удар упавшего тела стоит в файле на своём месте.
#[test]
fn a_film_sounds_as_the_montage_does() {
    let project = opened(json!([
        {"op": "clip.connect", "as": "box", "input": {"new": {
            "name": "Ящик",
            "content": {"shape": {"kind": "rectangle", "values": {"width": 100, "height": 100}}},
            "timeline": {"start": "0s", "end": "4s"}, "look": {"position_y": 200}}}},
        {"op": "physics.add", "input": {"clip": {"$created": "box"},
            "physics": {"values": {"acts": "solid", "bounce": 0}}}},
        {"op": "instrument.place", "input": {"new": {
            "name": "Барабан", "sound": {"name": "drum"}, "timeline": {"start": "0s", "end": "4s"},
            "plays": {"hits": {"of": [{"$created": "box"}]}}}}},
        {"op": "instrument.place", "as": "bell", "input": {"new": {
            "name": "Колокол", "sound": {"name": "bell"}, "values": {"level": 40},
            "timeline": {"start": "1.2s", "end": "3s"},
            "plays": {"notes": {"notes": [{"from": "0s", "to": "0.1s", "pitch": 84}]}}}}},
        {"op": "effect.add", "input": {"clip": {"$created": "bell"},
            "kind": {"named": {"name": "echo", "values": {"time": 0.25}}}}},
    ]));
    let folder = TempDir::new("export-music");
    let output = folder.file("film.mp4");
    let mut queue = ExportQueue::alone(Box::new(fake::FakeRunner::default()), 1);
    let order = request(&project, output.to_str().unwrap());
    let shelves = Shelves::of_system(crate::shelves::FootageLooks::usual());
    queue
        .submit(order, &project, FilmStyle::default(), &shelves)
        .unwrap();
    let mut task = ExportTask::new(queue.jobs()[0].snapshot(), Duration::MAX).unwrap();
    task.end_ticks = MediaTime::from_secs_f64(SECONDS).ticks();
    (task.width, task.height) = (320, 180);
    (task.frame_rate_numerator, task.frame_rate_denominator) = (30, 1);
    let task: ExportTask = serde_json::from_str(&serde_json::to_string(&task).unwrap()).unwrap();

    let project = task.montage().unwrap();
    let (project, knowledge) =
        hear_for_motions(project, &Knowledge::default(), &AtomicBool::new(false)).unwrap();
    let (gpu, offline) = (gpu(), HashSet::new());
    let (automation, cancel) = (SoundAutomation::default(), AtomicBool::new(false));
    let backstage = Backstage::new(
        &gpu,
        &task,
        (&project, &knowledge),
        ReadyPaths::default(),
        &offline,
        &automation,
        &cancel,
    );
    let montage = backstage.with_falls(&backstage.shelves, &ExportCoder::ready_picture());
    let montage = montage.map_err(|_| "монтаж не собран").unwrap();
    let shelves = &backstage.shelves;
    assert!(shelves.sounds.has_workshop(), "звук считает видеокарта");
    let written = heard(&montage, SECONDS);

    // Колокол без физики собирает и эталон; удар — первый звук ролика.
    let bell = clip_named(&project, "Колокол").value();
    let mut alone = montage.clone();
    alone.audio_clips.retain(|clip| clip.id == bell);
    let on_card = heard(&alone, SECONDS);
    let on_processor = heard(&reference(&project), SECONDS);
    let apart = on_card.iter().zip(&on_processor);
    let apart = apart.map(|(one, other)| (one - other).abs());
    assert!(apart.fold(0.0, f32::max) < 3e-5);
    assert!(loudest(&on_processor[2 * 60_000..]) > 0.02);

    export_with_ready_picture(
        Default::default(),
        &gpu,
        &montage,
        &settings(&task),
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .unwrap();
    let mut film = montage.clone();
    film.visual_tracks.clear();
    film.audio_tracks.clear();
    film.audio_clips = vec![audio_clip(1, output, 0.0, SECONDS, 0.0)];
    let read = heard(&film, SECONDS);
    assert!(
        likeness(&read, &written) > 0.99,
        "{}",
        likeness(&read, &written)
    );
    let onset = |sound: &[f32]| {
        let first = sound.iter().position(|value| value.abs() > 0.05).unwrap();
        (first / 2) as f64 / 48_000.0
    };
    assert!((onset(&read) - onset(&written)).abs() < 0.002);
    assert!((0.2..1.1).contains(&onset(&written)), "ящик упал");
}
