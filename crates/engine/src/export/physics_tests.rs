//! Физика сорвалась посреди экспорта: ролика, где предметы повисли в воздухе, человек не получает.
use super::{super::queue::ExportQueue, super::request::tests::request, *};
use crate::{
    export::fake,
    model::project::PHYSICS_STEPS,
    music_tests::opened,
    project_file::{decode, encode},
    solids::{
        awaited_tests::{Ahead, SHOWN},
        on_purpose,
    },
    test_support::TempDir,
};
use media_engine::{
    films::FilmStyle,
    test_support::gpu,
    time::MediaRange,
    timeline::{Material, VisualContent},
};
use serde_json::{Value, json};
use sound::Beat;
use std::{
    ops::Range,
    time::{Duration, Instant},
};

/// Столько записывают, если отрезка не назвали.
const FIRST_SECOND: Range<f64> = 0.0..1.0;
/// А столько — чтобы сбой, назначенный на первую половину секунды, пришёлся на середину: шаги считают порциями, и последняя успевает
/// перешагнуть названный.
const FIRST_SECONDS: Range<f64> = 0.0..2.0;
/// Дольше этого программная карта пару секунд падения не считает.
const PATIENCE: Duration = Duration::from_secs(60);

/// Ящик падает с секунды `starts`, а его мир срывается на шаге `breaks_at`. `before` и `after` — что ещё сделать с монтажом.
fn falling_from(starts: u32, breaks_at: usize, before: Value, after: Value) -> Project {
    let ends = starts + 4;
    let fall = json!([
        {"op": "clip.connect", "as": "box", "input": {"new": {
            "name": on_purpose::named(breaks_at),
            "content": {"shape": {"kind": "rectangle", "values": {"width": 100, "height": 100}}},
            "timeline": {"start": format!("{starts}s"), "end": format!("{ends}s")},
            "look": {"position_y": -300}}}},
        {"op": "physics.add", "input": {"clip": {"$created": "box"},
            "physics": {"values": {"acts": "solid"}}}},
    ]);
    let commands = [before, fall, after].into_iter().flat_map(|own| match own {
        Value::Array(own) => own,
        other => panic!("ждали списка: {other}"),
    });
    opened(commands.collect())
}

fn falling(breaks_at: usize, after: Value) -> Project {
    falling_from(0, breaks_at, json!([]), after)
}

/// Сорвался ли хоть один расчёт монтажа, пусть его и не видно.
fn has_broken_anywhere(timeline: &Timeline) -> bool {
    let ever = MediaRange::new(MediaTime::ZERO, MediaTime::MAX);
    let mut clips = timeline.visual_tracks.iter().flat_map(|track| &track.clips);
    clips.any(|clip| {
        let own = clip.reckoning.as_ref();
        let inside = match &clip.content {
            VisualContent::Media(segment) => match &segment.material {
                Material::Montage(inner) => has_broken_anywhere(inner),
                _ => false,
            },
            _ => false,
        };
        inside || own.is_some_and(|own| own.broken_within(ever).is_some())
    })
}

/// Чем кончилась запись отрезка и что осталось в папке.
fn written(
    project: &Project,
    seconds: Range<f64>,
    waits_for_the_break: bool,
) -> (Result<(), Stop>, Vec<String>) {
    let foretold = |timeline: &Timeline, settings: &ExportSettings| {
        PhysicsWatch::of_film(timeline, &settings.frames(), settings.range)
    };
    written_with(project, seconds, waits_for_the_break, &foretold)
}

/// То же о монтаже, где никто не падает: пути камеры в нём известны такие.
pub(super) fn written_along(
    project: &Project,
    paths: ReadyPaths,
) -> (Result<(), Stop>, Vec<String>) {
    let calm = |timeline: &Timeline, _: &ExportSettings| {
        PhysicsWatch::of_sound(timeline, MediaRange::new(MediaTime::ZERO, MediaTime::ZERO))
    };
    written_of(
        (project, paths),
        FIRST_SECOND,
        false,
        &calm,
        &agreed_beforehand(),
    )
}

/// То же, но за чем следить заранее, решает `foretell`.
fn written_with(
    project: &Project,
    seconds: Range<f64>,
    waits_for_the_break: bool,
    foretell: &dyn Fn(&Timeline, &ExportSettings) -> PhysicsWatch,
) -> (Result<(), Stop>, Vec<String>) {
    let paths = ReadyPaths::default();
    let word = &agreed_beforehand();
    written_of(
        (project, paths),
        seconds,
        waits_for_the_break,
        foretell,
        word,
    )
}

/// Слово редактора о переезде лежит заранее: здесь проверяют не право на файл.
pub(super) fn agreed_beforehand() -> EditorWord {
    let (say, heard) = channel();
    say.send(()).unwrap();
    EditorWord {
        heard,
        wait: PATIENCE,
    }
}

/// [`written_along`] без звуковой и прочей физики, а слово редактора — какое назвали.
pub(super) fn written_when(
    project: &Project,
    word: &EditorWord,
) -> (Result<(), Stop>, Vec<String>) {
    let calm = |timeline: &Timeline, _: &ExportSettings| {
        PhysicsWatch::of_sound(timeline, MediaRange::new(MediaTime::ZERO, MediaTime::ZERO))
    };
    let paths = ReadyPaths::default();
    written_of((project, paths), FIRST_SECOND, false, &calm, word)
}

fn written_of(
    (project, paths): (&Project, ReadyPaths),
    seconds: Range<f64>,
    waits_for_the_break: bool,
    foretell: &dyn Fn(&Timeline, &ExportSettings) -> PhysicsWatch,
    word: &EditorWord,
) -> (Result<(), Stop>, Vec<String>) {
    let folder = TempDir::new("export-physics");
    let output = folder.file("film.mp4");
    let shelves = Shelves::of_system(crate::shelves::FootageLooks::usual());
    let task = task_of(project, seconds, &output, &shelves);
    let (gpu, offline) = (gpu(), HashSet::new());
    let (knowledge, automation) = (Knowledge::default(), SoundAutomation::default());
    let cancel = AtomicBool::new(false);
    let backstage = Backstage::new(
        &gpu,
        &task,
        (project, &knowledge),
        paths,
        &offline,
        &automation,
        &cancel,
    );
    let coder = ExportCoder::ready_picture();
    let timeline = backstage.with_falls(&backstage.shelves, &coder).unwrap();
    let started = Instant::now();
    while waits_for_the_break && !has_broken_anywhere(&timeline) {
        assert!(started.elapsed() < PATIENCE, "мир так и не сорвался");
        std::thread::sleep(Duration::from_millis(1));
    }
    let settings = settings(&task);
    let physics = foretell(&timeline, &settings);
    let cancel = &cancel;
    let outcome = write_down(project, &physics, (cancel, word), &mut |_| {}, |watch| {
        let errand = ExportErrand::default();
        export_for(errand, coder, &gpu, &timeline, &settings, cancel, watch)
    });
    let left = std::fs::read_dir(output.parent().unwrap()).unwrap();
    let left = left.map(|file| file.unwrap().file_name().into_string().unwrap());
    (outcome, left.collect())
}

/// Поручение помощнику: записать этот отрезок в маленький ролик.
fn task_of(
    project: &Project,
    seconds: Range<f64>,
    output: &std::path::Path,
    shelves: &Shelves,
) -> ExportTask {
    let mut queue = ExportQueue::alone(Box::new(fake::FakeRunner::default()), 1);
    let order = request(project, output.to_str().unwrap());
    queue
        .submit(order, project, FilmStyle::default(), shelves)
        .unwrap();
    let mut task = ExportTask::new(queue.jobs()[0].snapshot(), PATIENCE).unwrap();
    task.start_ticks = MediaTime::from_secs_f64(seconds.start).ticks();
    task.end_ticks = MediaTime::from_secs_f64(seconds.end).ticks();
    (task.width, task.height) = (320, 180);
    (task.frame_rate_numerator, task.frame_rate_denominator) = (30, 1);
    task
}

fn is_refused(outcome: &Result<(), Stop>) -> bool {
    let physics = HelperFailure::Engine(EngineRefusal::Physics);
    matches!(outcome, Err(Stop::Failed(why)) if *why == physics)
}

/// Сорвалась на середине отрезка, на первом шаге или не собралась вовсе — ролика нет, и недописанного рядом тоже.
#[test]
fn a_film_whose_physics_broke_is_refused_and_leaves_nothing() {
    for step in [PHYSICS_STEPS as usize / 2, 1, 0] {
        let (outcome, left) = written(&falling(step, json!([])), FIRST_SECONDS, false);
        assert!(is_refused(&outcome), "шаг {step}: {outcome:?}");
        assert_eq!(left, [] as [&str; 0], "шаг {step}");
    }
}

/// Отрезок начинается, когда пола на экране уже нет, а падение в нём помнит, был ли пол. Вырезали его до половины, и больше некому — файла нет, и клип назван. Вырезали весь — ролик пишут.
#[test]
fn a_film_is_refused_while_its_physics_lacks_an_outline() {
    let scene = Ahead::new("export-awaited");
    let (gpu, offline, cancel) = (gpu(), HashSet::new(), AtomicBool::new(false));
    let (knowledge, automation) = (Knowledge::default(), SoundAutomation::default());
    let coder = ExportCoder::ready_picture();
    let folder = TempDir::new("export-awaited-film");
    let output = folder.file("film.mp4");
    let assembled = || {
        let task = task_of(scene.project(), 3.0..4.0, &output, &scene.shelves);
        let (paths, project) = (ReadyPaths::default(), (scene.project(), &knowledge));
        let mut backstage =
            Backstage::new(&gpu, &task, project, paths, &offline, &automation, &cancel);
        // Свои полки помощник берёт из кеша человека.
        backstage.shelves = scene.shelves.clone();
        backstage
            .trusted(&coder, &settings(&task), &|| true)
            .map(|_| ())
    };
    scene.cuts(0.0, SHOWN / 2.0);
    let refusal = EngineRefusal::NotCutOut {
        clip: "Пол".to_owned(),
        number: Some(scene.floor.value()),
    };
    let outcome = assembled();
    let is_named = matches!(&outcome, Err(Stop::Failed(why)) if *why == refusal.into());
    assert!(is_named, "{outcome:?}");
    scene.cuts(SHOWN / 2.0, SHOWN);
    let outcome = assembled();
    assert!(outcome.is_ok(), "{outcome:?}");
}

/// Заранее беды не увидел никто, и о ней говорит само рисование. Для человека это тот же отказ.
#[test]
fn the_drawing_itself_refuses_a_film_without_physics() {
    let unforeseen = |timeline: &Timeline, _: &ExportSettings| {
        PhysicsWatch::of_sound(timeline, MediaRange::new(MediaTime::ZERO, MediaTime::ZERO))
    };
    let project = falling(PHYSICS_STEPS as usize / 2, json!([]));
    let (outcome, left) = written_with(&project, FIRST_SECONDS, false, &unforeseen);
    assert!(is_refused(&outcome), "{outcome:?}");
    assert_eq!(left, [] as [&str; 0]);
}

/// Барабан ждёт удара ещё до первого кадра, а графика прячет падение внутри себя: молчать нельзя и тут.
#[test]
fn physics_inside_a_graphic_and_behind_a_drum_counts_too() {
    let drum = json!([{"op": "instrument.place", "input": {"new": {
        "name": "Барабан", "sound": {"name": "drum"}, "timeline": {"start": "0s", "end": "4s"},
        "plays": {"hits": {"of": [{"$created": "box"}]}}}}}]);
    let folded = json!([{"op": "graphic.fold", "input": {"clips": [{"$created": "box"}]}}]);
    for more in [drum, folded] {
        let (outcome, left) = written(&falling(30, more.clone()), FIRST_SECONDS, false);
        assert!(is_refused(&outcome), "{more}: {outcome:?}");
        assert_eq!(left, [] as [&str; 0], "{more}");
    }
}

/// Сорвалось то, чего в отрезке уже нет: он досчитан, и отказывать не за что.
#[test]
fn physics_broken_after_the_piece_does_not_stop_it() {
    let late = PHYSICS_STEPS as usize * 2;
    let (outcome, left) = written(&falling(late, json!([])), FIRST_SECOND, true);
    outcome.unwrap();
    assert_eq!(left, ["film.mp4"]);
}

/// Прячет падающий ящик в графику.
fn folded() -> Value {
    json!({"op": "graphic.fold", "as": "graphic", "input": {"clips": [{"$created": "box"}]}})
}

fn shape(name: &str, end: &str) -> Value {
    json!({"op": "clip.connect", "as": name, "input": {"new": {
        "content": {"shape": {"kind": "rectangle"}}, "timeline": {"start": "0s", "end": end}}}})
}

/// Переход показывает графику раньше, чем начался её клип, и предмет в ней уже висит.
#[test]
fn a_transition_shows_the_broken_graphic_before_its_place() {
    let joined = json!([
        folded(),
        {"op": "clip.move", "input": {"clip": {"$created": "graphic"}, "start": "1s",
            "to": {"$created": "plate"}}},
        {"op": "transition.add", "input": {"duration": "1s",
            "joint": {"cut": {"outgoing": {"$created": "plate"}, "incoming": {"$created": "graphic"}}},
            "kind": {"named": {"name": "cross_dissolve"}}}},
    ]);
    let project = falling_from(1, 0, json!([shape("plate", "1s")]), joined);
    let (outcome, left) = written(&project, 0.0..0.9, true);
    assert!(is_refused(&outcome), "{outcome:?}");
    assert_eq!(left, [] as [&str; 0]);
    // До перехода графики ещё не видно, и отказывать не за что.
    let (outcome, _) = written(&project, 0.0..0.4, true);
    outcome.unwrap();
}

/// От составного клипа оставили первую секунду, а сорвалось то, чего в ней уже не видно. Своё время идёт только в клипе со своей скоростью:
/// обычный падает в общем мире монтажа, и тот кончается вместе с ним. Края у него отпущены: иначе обрезка укоротила бы и содержимое.
#[test]
fn only_the_shown_piece_of_a_compound_matters() {
    let trimmed = |speed: &str, breaks_at: usize, waits_for_the_break: bool| {
        let commands = json!([
            folded(),
            {"op": "clip.set_ends", "input": {"clip": {"$created": "graphic"}, "ends": "loose"}},
            {"op": "clip.set_speeds", "input": {"paces": [
                {"clip": {"$created": "graphic"}, "speed": {"speed": speed}}]}},
            {"op": "clip.trim_to",
                "input": {"clips": [{"$created": "graphic"}], "edge": "end", "at": "1s"}},
        ]);
        let project = falling(breaks_at, commands);
        written(&project, FIRST_SECOND, waits_for_the_break).0
    };
    let second = PHYSICS_STEPS as usize;
    trimmed("1", second * 3, false).unwrap();
    // Шаги считают порциями, и сорвать расчёт надо в самом начале: иначе показанное успели бы досчитать.
    assert!(is_refused(&trimmed("1", 2, true)));
    // Ускоренный вдвое показывает за секунду две, замедленный — половину. Ровно через секунду порция кончается сама.
    assert!(is_refused(&trimmed("2", second, true)));
    trimmed("2", second * 3, true).unwrap();
    assert!(is_refused(&trimmed("1/2", 2, true)));
    trimmed("1/2", second * 2, true).unwrap();
}

/// Ящика уже нет, а барабан, который ответил бы на его удар, ещё звучал бы. Спустя минуту не слышно и его.
#[test]
fn a_missing_strike_matters_while_it_would_ring() {
    let drum = json!([{"op": "instrument.place", "input": {"new": {
        "name": "Барабан", "sound": {"name": "drum"}, "timeline": {"start": "0s", "end": "4s"},
        "plays": {"hits": {"of": [{"$created": "box"}]}}}}}]);
    let project = falling_from(0, 30, json!([shape("plate", "70s")]), drum);
    let (outcome, _) = written(&project, 4.0..4.2, true);
    assert!(is_refused(&outcome), "{outcome:?}");
    let (outcome, _) = written(&project, 60.0..60.2, true);
    outcome.unwrap();
}

/// Песня, где посередине темп в шестнадцать раз медленнее: четыре быстрые доли, полдоли за две секунды, и снова быстро.
fn with_a_slow_middle(project: &Project) -> Project {
    let mut file: Value = serde_json::from_slice(&encode(project).unwrap()).unwrap();
    let (slow, fast) = (Beat::new(4, 0, 1), Beat::new(4, 1, 2));
    file["project"]["music"]["tempos"] = json!([
        {"bpm": 240.0},
        {"from_beat": slow.places(), "bpm": 15.0},
        {"from_beat": fast.places(), "bpm": 240.0},
    ]);
    decode(file.to_string().as_bytes()).unwrap()
}

/// Нота от удара длится четыре доли: по краям клипа это секунда, а в медленной середине почти три. Ящика давно нет, но нота ещё тянется.
#[test]
fn a_note_held_through_a_slow_tempo_still_needs_its_strike() {
    let project = opened(json!([
        {"op": "music.set_tempo", "input": {"tempo": 240}},
        shape("plate", "8s"),
        {"op": "clip.connect", "as": "box", "input": {"new": {
            "name": on_purpose::named(30),
            "content": {"shape": {"kind": "rectangle", "values": {"width": 100, "height": 100}}},
            "timeline": {"start": "0s", "end": "1.5s"}, "look": {"position_y": -300}}}},
        {"op": "physics.add", "input": {"clip": {"$created": "box"},
            "physics": {"values": {"acts": "solid"}}}},
        {"op": "instrument.place", "input": {"new": {
            "name": "Подклад", "sound": {"name": "pad"}, "timeline": {"start": "0s", "end": "4s"},
            "values": {"release": 0.1},
            "plays": {"hits": {"of": [{"$created": "box"}], "pitch": 60, "length": "4q"}}}}},
    ]));
    let project = with_a_slow_middle(&project);
    let (outcome, _) = written(&project, 3.0..3.2, true);
    assert!(is_refused(&outcome), "{outcome:?}");
    // Последний удар возможен в полторы секунды, и к шестой его ноты уже не слышно.
    let (outcome, _) = written(&project, 6.0..6.2, true);
    outcome.unwrap();
}
