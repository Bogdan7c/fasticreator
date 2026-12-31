//! Физика сорвалась посреди экспорта: ролика, где предметы повисли в воздухе, человек не получает.
use super::{super::queue::ExportQueue, super::request::tests::request, *};
use crate::{
    export::fake, model::project::PHYSICS_STEPS, music_tests::opened, solids::on_purpose,
    test_support::TempDir,
};
use media_engine::{
    export::stand::export_watched_with_ready_picture, films::FilmStyle, test_support::gpu,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Столько длится записанный отрезок.
const SECONDS: f64 = 1.0;
/// Дольше этого программная карта пару секунд падения не считает.
const PATIENCE: Duration = Duration::from_secs(60);

/// Ящик падает, а его мир срывается на шаге `breaks_at`. `after` — что ещё сделать с монтажом.
fn falling(breaks_at: usize, after: Value) -> Project {
    let mut commands = json!([
        {"op": "clip.connect", "as": "box", "input": {"new": {
            "name": on_purpose::named(breaks_at),
            "content": {"shape": {"kind": "rectangle", "values": {"width": 100, "height": 100}}},
            "timeline": {"start": "0s", "end": "4s"}, "look": {"position_y": -300}}}},
        {"op": "physics.add", "input": {"clip": {"$created": "box"},
            "physics": {"values": {"acts": "solid"}}}},
    ]);
    let more = after.as_array().unwrap().iter().cloned();
    commands.as_array_mut().unwrap().extend(more);
    opened(commands)
}

/// Чем кончилась запись первой секунды и что осталось в папке.
fn written(project: &Project, waits_for_the_break: bool) -> (Result<(), Stop>, Vec<String>) {
    let folder = TempDir::new("export-physics");
    let output = folder.file("film.mp4");
    let mut queue = ExportQueue::new(Box::new(fake::FakeRunner::default()), 1);
    let order = request(project, output.to_str().unwrap());
    let shelves = Shelves::of_system(crate::shelves::FootageLooks::usual());
    queue
        .submit(order, project, FilmStyle::default(), &shelves)
        .unwrap();
    let mut task = ExportTask::new(queue.jobs()[0].snapshot()).unwrap();
    task.end_ticks = MediaTime::from_secs_f64(SECONDS).ticks();
    (task.width, task.height) = (320, 180);
    (task.frame_rate_numerator, task.frame_rate_denominator) = (30, 1);
    let Assembled { timeline, plan, .. } = assemble(
        &gpu(),
        &task,
        (project, &Knowledge::default()),
        ReadyPaths::default(),
        &HashSet::new(),
        &SoundAutomation::default(),
    )
    .unwrap();
    let whole = Time::ZERO..Time::from_ticks(i64::MAX);
    let anywhere = PhysicsWatch::over(&plan, whole);
    let started = Instant::now();
    while waits_for_the_break && !anywhere.has_broken() {
        assert!(started.elapsed() < PATIENCE, "мир так и не сорвался");
        std::thread::sleep(Duration::from_millis(1));
    }
    let physics = PhysicsWatch::over(&plan, Time::ZERO..Time::from_ticks(task.end_ticks));
    let cancel = AtomicBool::new(false);
    let settings = settings(&task);
    let outcome = write_down(&physics, &cancel, &mut |_| {}, |watch| {
        export_watched_with_ready_picture(
            ExportErrand::default(),
            &gpu(),
            &timeline,
            &settings,
            &cancel,
            watch,
        )
    });
    let left = std::fs::read_dir(output.parent().unwrap()).unwrap();
    let left = left.map(|file| file.unwrap().file_name().into_string().unwrap());
    (outcome, left.collect())
}

fn is_refused(outcome: &Result<(), Stop>) -> bool {
    let physics = HelperFailure::Engine(EngineRefusal::Physics);
    matches!(outcome, Err(Stop::Failed(why)) if *why == physics)
}

/// Сорвалась на середине отрезка, на первом шаге или не собралась вовсе — ролика нет, и недописанного рядом тоже.
#[test]
fn a_film_whose_physics_broke_is_refused_and_leaves_nothing() {
    for step in [PHYSICS_STEPS as usize / 2, 1, 0] {
        let (outcome, left) = written(&falling(step, json!([])), false);
        assert!(is_refused(&outcome), "шаг {step}: {outcome:?}");
        assert_eq!(left, [] as [&str; 0], "шаг {step}");
    }
}

/// Барабан ждёт удара ещё до первого кадра, а графика прячет падение внутри себя: молчать нельзя и тут.
#[test]
fn physics_inside_a_graphic_and_behind_a_drum_counts_too() {
    let drum = json!([{"op": "instrument.place", "input": {"new": {
        "name": "Барабан", "sound": {"name": "drum"}, "timeline": {"start": "0s", "end": "4s"},
        "plays": {"hits": {"of": [{"$created": "box"}]}}}}}]);
    let folded = json!([{"op": "graphic.fold", "input": {"clips": [{"$created": "box"}]}}]);
    for more in [drum, folded] {
        let (outcome, left) = written(&falling(30, more.clone()), false);
        assert!(is_refused(&outcome), "{more}: {outcome:?}");
        assert_eq!(left, [] as [&str; 0], "{more}");
    }
}

/// Сорвалось то, чего в отрезке уже нет: он досчитан, и отказывать не за что.
#[test]
fn physics_broken_after_the_piece_does_not_stop_it() {
    let late = PHYSICS_STEPS as usize * 2;
    let (outcome, left) = written(&falling(late, json!([])), true);
    outcome.unwrap();
    assert_eq!(left, ["film.mp4"]);
}
