//! События движка говорят то, что было на самом деле: числа из записей сверены с тем, что видно снаружи. Отдельная
//! программа: журнал у процесса один на всех.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use color::{Lut, LutInput};
use common::*;
use gpu::{Gpu, Validation};
use media_engine::{
    playback::{
        PlaybackPhase, Player, PlayerStatus,
        stand::{StandCard, player_of, wait_for},
    },
    render::{FrameRenderer, RenderPace},
    stacks::StackShelf,
    test_support::*,
    timeline::*,
};
use recorder::{Entry, FlightRecorder, Story};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};
use trace::{FrameId, FrameTrace, Id, Level, Number};

#[test]
fn the_engine_tells_what_really_happened() {
    let flight = black_box(Level::Telemetry);
    let gpu = gpu();
    a_cache_that_answered_is_not_called_empty(&flight, &gpu);
    a_color_table_rides_to_the_card_once(&flight, &gpu);
    every_ordered_frame_has_one_end(&flight, &gpu);
    a_frame_that_failed_says_why(&flight);
}

/// Титр, который не меняется: картинку его букв запоминают.
fn title(id: u64) -> VisualClip {
    let white = Rgba {
        red: 255,
        green: 255,
        blue: 255,
        alpha: 255,
    };
    let content = TextContent {
        text: "Титр".into(),
        font: TextFont::default(),
        parts: Vec::new(),
        alignment: TextAlignment::Center,
        placement: TextPlacement::MIDDLE,
        motion: None,
        word_starts: Vec::new(),
        digits: Digits::AsDrawn,
        counting: None,
        look: TextLooks::Constant(TextLook::plain(50.0, white)),
    };
    let content = VisualContent::Text(Box::new(content));
    clip(id, content, VisualStyle::default())
}

fn masked(mut clip: VisualClip) -> VisualClip {
    let mask = Mask {
        shape: MaskShape::Ellipse {
            size: [200.0, 100.0],
        },
        operation: MaskOperation::Add,
        anchor: MaskAnchor::Clip,
        center: [0.0; 2],
        rotation_degrees: 0.0,
        feather: 0.0,
        expansion: 0.0,
        opacity: 1.0,
        presence: 1.0,
        inverted: false,
    };
    clip.masks = vec![mask].into();
    clip
}

/// Столько раз рисуют один и тот же кадр. Картинку титра кладут в запас, только когда он постоял.
const TIMES: usize = 10;

/// Один и тот же кадр рисуют несколько раз: сначала ответа ни у кого нет, потом он лежит готовый. На диске готового нет
/// ни разу.
fn a_cache_that_answered_is_not_called_empty(flight: &FlightRecorder, gpu: &Gpu) {
    let story = Scene::begin(flight);
    let mut scene = montage(vec![masked(footage(1, raw_pictures(), 0.0, 2.0))]);
    scene.visual_tracks.push(VisualTrack {
        clips: vec![title(2)],
        transitions: Vec::new(),
    });
    let scene = Arc::new(scene);
    let folder =
        std::env::temp_dir().join(format!("fasticreator-no-stacks-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let shelf = StackShelf::open(folder.clone());
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let frames: Vec<FrameTrace> = (0..TIMES).map(|_| FrameTrace::ordered(None)).collect();
    for frame in &frames {
        renderer.work_for(*frame);
        let drawn = renderer.render_with_stacks(&scene, seconds(0.5), CANVAS, &shelf);
        assert_eq!(drawn.unwrap().issues, []);
    }
    drop(renderer);
    std::fs::remove_dir_all(folder).unwrap();

    let story = story.so_far();
    // Кто из них ответил на каждом кадре по порядку.
    let answered = |cache: i64| -> Vec<bool> {
        let about = |frame: &FrameTrace| {
            let mut looked = named(&story, "cache.looked").filter(|entry| {
                entry.is_about(frame.work.unwrap()) && whole(entry, "cache") == cache
            });
            let entry = looked.next().expect("в кеш заглядывают каждый кадр");
            assert!(looked.next().is_none(), "один счёт на кадр");
            match (whole(entry, "hits"), whole(entry, "misses")) {
                (1, 0) => true,
                (0, 1) => false,
                other => panic!("кеш {cache}: спрашивали один раз, а записано {other:?}"),
            }
        };
        frames.iter().map(about).collect()
    };
    let [film, title, mask, stack] = [1, 2, 3, 4].map(answered);
    let after_the_first: Vec<bool> = (0..TIMES).map(|time| time > 0).collect();
    assert_eq!(film, after_the_first, "кадр файла");
    for (name, answers) in [("титр", title), ("маска", mask)] {
        assert!(!answers[0], "{name}: в первый раз ответа ещё нет");
        assert!(answers[TIMES - 1], "{name}: в последний раз он уже готов");
        assert!(answers.is_sorted(), "{name}: {answers:?}");
    }
    assert_eq!(stack, [false; TIMES], "готовых склеек на диске нет");
    // В видеопамять кадр переложили один раз: дальше его брали готовым.
    let imported = named(&story, "decoding.import").filter_map(|entry| entry.value("clip"));
    assert_eq!(
        imported.map(|clip| clip.number).collect::<Vec<_>>(),
        [Number::Whole(1)]
    );
}

/// Таблицу цвета везут в видеопамять один раз, ради первого кадра. Остальные находят её на месте.
fn a_color_table_rides_to_the_card_once(flight: &FlightRecorder, gpu: &Gpu) {
    const CUBE: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 0.5\n";
    let story = Scene::begin(flight);
    let mut graded = plain(1, 0.0, 2.0);
    graded.effects = vec![VideoEffect::Lut {
        table: Arc::new(Lut::from_cube_file("own".into(), CUBE).unwrap()),
        input: LutInput::Screen,
        strength: 1.0,
    }]
    .into();
    let scene = montage(vec![graded]);
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let frames: Vec<FrameTrace> = (0..TIMES).map(|_| FrameTrace::ordered(None)).collect();
    for frame in &frames {
        renderer.work_for(*frame);
        let drawn = renderer.render(&scene, seconds(0.5), CANVAS).unwrap();
        assert_eq!(drawn.issues, []);
    }
    let story = story.so_far();
    let rides: Vec<&Entry> = named(&story, "color.table").collect();
    // Начало и конец одной поездки, и ехала она ради первого кадра.
    assert_eq!(rides.len(), 2);
    assert_eq!(whole(rides[0], "points"), 8);
    let first = Id::from(frames[0].work.unwrap());
    assert!(rides[0].causes().eq([first]));
    let looked = named(&story, "cache.looked").filter(|entry| whole(entry, "cache") == 5);
    let answers: Vec<_> = looked
        .map(|entry| (whole(entry, "hits"), whole(entry, "misses")))
        .collect();
    let expected = (0..TIMES).map(|time| if time == 0 { (0, 1) } else { (1, 0) });
    assert_eq!(answers, expected.collect::<Vec<_>>());
}

/// Что стало с каждым заказанным кадром.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Handed,
    TakenLate,
    Unused,
    Failed,
}

fn ends(story: &Story) -> BTreeMap<FrameId, Vec<End>> {
    let ordered = named(story, "playback.frame.ordered");
    let mut ends: BTreeMap<_, _> = ordered.map(|entry| (frame_of(entry), Vec::new())).collect();
    for entry in story.entries() {
        let end = match entry.name() {
            "playback.frame.handed" => End::Handed,
            "playback.frame.skipped" if whole(entry, "why") == 2 => End::TakenLate,
            "playback.frame.unused" => End::Unused,
            "playback.frame.failed" => End::Failed,
            _ => continue,
        };
        ends.get_mut(&frame_of(entry)).unwrap().push(end);
    }
    ends
}

/// Опрашивает проигрыватель, как окно, и отдаёт первый кадр, который подойдёт.
#[track_caller]
fn taken(player: &Player, fits: impl Fn(&PlayerStatus) -> bool) -> PlayerStatus {
    wait_for(|| {
        let status = player.poll();
        (status.frame.is_some() && fits(&status)).then_some(status)
    })
}

/// Окно то приходит вовремя, то нет, человек прыгает и останавливает игру, а потом закрывает проигрыватель. Каждый
/// заказанный кадр кончается ровно одним: его забрали, забрали поздно или он не понадобился.
fn every_ordered_frame_has_one_end(flight: &FlightRecorder, gpu: &Gpu) {
    let scene = Scene::begin(flight);
    let told = |name: &str| named(&scene.so_far(), name).count();
    let card = StandCard::default();
    let montage = montage(vec![plain(1, 0.0, 6.0)]);
    let player = player_of(&card, gpu.clone(), montage, Arc::new(|| {}));
    let still = taken(&player, |_| true).frame.unwrap().trace;

    // Пока окно не приходит, впрок рисуют три кадра и останавливаются.
    player.play(1.0);
    wait_for(|| (told("playback.ready_frames") == 4).then_some(()));
    std::thread::sleep(Duration::from_millis(300));
    let story = scene.so_far();
    let waiting = named(&story, "playback.ready_frames").map(|entry| whole(entry, "frames"));
    assert!(waiting.eq([0, 0, 1, 2]), "первый ноль — кадр паузы");

    // На сколько каждый забранный кадр отстал от звука, видно и снаружи: место игры и место кадра.
    let mut behind = BTreeMap::new();
    let mut take = |status: &PlayerStatus| {
        let Some(frame) = &status.frame else { return };
        let late = status.position.as_secs_f64() - frame.at.as_secs_f64();
        behind.insert(frame.trace.frame.unwrap(), late);
    };
    let first = taken(&player, |_| true);
    assert_eq!(first.phase, PlaybackPhase::Playing);
    take(&first);
    let until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < until {
        take(&player.poll());
        std::thread::sleep(Duration::from_millis(2));
    }
    // Прыгают посреди игры и останавливают её: нарисованное впрок пропадает.
    player.seek(seconds(3.0));
    take(&taken(&player, |status| status.position >= seconds(3.0)));
    player.pause();
    // На паузе прыгают дважды, а окно приходит только за последним.
    for at in [1.0, 2.0].map(seconds) {
        player.seek(at);
        wait_for(|| {
            let story = scene.so_far();
            let ordered = named(&story, "playback.frame.ordered");
            let ordered: Vec<i64> = ordered.map(|entry| whole(entry, "at")).collect();
            // Заказан — ещё не нарисован: ждём и конца его работы.
            let prepared = named(&story, "playback.frame.prepare").count();
            let is_drawn = ordered.last() == Some(&at.ticks()) && prepared == ordered.len() * 2;
            is_drawn.then_some(())
        });
    }
    taken(&player, |status| {
        status.frame.as_ref().unwrap().at == seconds(2.0)
    });
    // Закрывают его тоже посреди игры, с кадрами впрок.
    player.play(1.0);
    taken(&player, |status| status.phase == PlaybackPhase::Playing);
    let story = scene.story(player);
    let ends = ends(&story);
    for (frame, ends) in &ends {
        assert_eq!(ends.len(), 1, "кадр {frame:?}: {ends:?}");
    }
    let all: Vec<End> = ends.values().flatten().copied().collect();
    for end in [End::Handed, End::TakenLate, End::Unused] {
        assert!(all.contains(&end), "{end:?}");
    }
    // Кадр паузы готов, когда видеокарта закончила ту самую отправку, которую он назвал окну.
    let mut ready = named(&story, "playback.frame.ready");
    let ready = ready.find(|entry| entry.is_about(still.frame.unwrap()));
    assert!(
        ready
            .unwrap()
            .causes()
            .eq([Id::from(still.submission.unwrap())])
    );
    let handed: Vec<&Entry> = named(&story, "playback.frame.handed").collect();
    let paused = handed
        .iter()
        .find(|entry| frame_of(entry) == still.frame.unwrap());
    assert!(
        paused.unwrap().value("behind").is_none(),
        "паузе опаздывать некуда"
    );
    for entry in &handed {
        let Some(late) = behind.get(&frame_of(entry)) else {
            continue;
        };
        // Пока первый отсчёт не дошёл до динамика, часы стоят и отставать не от чего.
        let told = entry.value("behind").map_or(0, |_| whole(entry, "behind"));
        let told = told as f64 / 1e9;
        // Часы карты между двумя вопросами успевают подправиться на миллисекунды.
        assert!((told - late.max(0.0)).abs() < 0.01, "{told} и {late}");
    }
    let most = behind.values().copied().fold(0.0, f64::max);
    assert!(most > 0.1, "окно приходило поздно: {most}");
}

/// Кадр, которого видеокарта нарисовать не может, назван несостоявшимся, и код отказа — тот же, что у самого кадра.
fn a_frame_that_failed_says_why(flight: &FlightRecorder) {
    let scene = Scene::begin(flight);
    // Строгая проверка сама ругается на такой размер, а речь здесь не о ней.
    let gpu = Gpu::headless(Validation::Off).unwrap();
    let montage = montage(vec![plain(1, 0.0, 6.0)]);
    let player = player_of(&StandCard::default(), gpu, montage.clone(), Arc::new(|| {}));
    taken(&player, |_| true);
    let absurd = PixelSize {
        width: 1 << 30,
        height: 1 << 30,
    };
    player.set_content(Arc::new(montage), absurd);
    let failed = taken(&player, |status| {
        !status.frame.as_ref().unwrap().issues.is_empty()
    });
    let failed = failed.frame.unwrap();
    let fault = failed.issues[0]
        .error
        .gpu_fault()
        .expect("отказала видеокарта");
    let story = scene.story(player);
    let mut told = named(&story, "playback.frame.failed");
    let told = told.find(|entry| entry.is_about(failed.trace.frame.unwrap()));
    let code = whole(told.unwrap(), "code");
    assert_eq!(code, 100 + gpu::journal::fault_number(fault));
}
