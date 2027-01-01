//! Лента с местами тел: сколько она занимает, как её выбрасывают и возвращают, и что из видеопамяти уходит процессору.
#![allow(clippy::unwrap_used)]
use super::{
    hit_tests::timeline,
    picture_tests::VIEW,
    stage_of,
    tests::{Stage, range, seconds},
    works::SolidsWorks,
};
use crate::{
    journal::{BROUGHT_BACK, COUNTED, Store, WorldIs, heard},
    model::{
        physics::{Physics, PhysicsKnob as Knob, PhysicsRole},
        project::ClipSpec,
    },
    plan::PlaybackPlan,
    timeline::to_media_time,
};
use media_engine::{
    journal::LOOKED,
    render::{FrameRenderer, RenderPace},
    test_support::{gpu, own_gpu},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Дольше мир не досчитывают, даже когда рядом идут сотни проверок на программной видеокарте.
const PATIENCE: Duration = Duration::from_secs(120);

/// Лента не помещается, и далёкие секунды выброшены. Кадр и окно всё равно получают то же самое, в каком порядке бы их ни
/// смотрели.
#[test]
fn a_forgotten_second_is_counted_again_and_is_the_same() {
    let mut stage = Stage::new();
    let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    stage.set(load, Knob::Bounce, 80.0.into());
    stage.set(
        load,
        Knob::Throw,
        property::KnobValue::Vector2([200.0, 0.0]),
    );
    let moments = [0.4, 5.6, 2.2, 0.41, 3.99, 4.01, 1.0];
    let places = |stage: &Stage| moments.map(|at| stage.look(load, at));
    let whole = places(&stage);
    let way: Vec<_> = moments.iter().map(|at| seconds(*at)).collect();
    let keys = |stage: &Stage| {
        let bodies = stage.plan().bodies().unwrap();
        // Кнопка ждёт пару секунд и сдаётся, а человек нажимает ещё раз. Когда рядом идут сотни проверок, сдаётся она часто.
        const PRESSES: usize = 30;
        let mut answers = (0..PRESSES).filter_map(|_| bodies.rides_of(load, &way).shown());
        answers.next().unwrap()
    };
    let kept = keys(&stage);

    // Места хватает на одну секунду из шести.
    stage.works = SolidsWorks::within(1, gpu(), Arc::new(|| {})).unwrap();
    // Монтаж держат, как его держит плеер: тогда выбрасывает только нехватка места.
    let plan: PlaybackPlan = stage.plan();
    let _bodies = plan.bodies();
    assert_eq!(places(&stage), whole);
    assert_eq!(keys(&stage), kept);
    assert_eq!(places(&stage), whole);
    let left = stage.works.reels();
    assert!((1..=5).contains(&left), "{left} кусков");
}

/// Пока показывают один выброшенный и возвращённый кусок, следующий уже возвращают: на границе показ не встаёт.
#[test]
fn the_next_piece_is_ready_before_it_is_needed() {
    let mut stage = Stage::new();
    let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    stage.works = SolidsWorks::within(1, gpu(), Arc::new(|| {})).unwrap();
    let plan = stage.plan();
    let bodies = plan.bodies().unwrap();
    let whole = super::stage_of(&bodies).unwrap();
    let is_there = |reel: usize| whole.course().progress().reel(reel).is_some();
    let comes = |reel: usize| {
        let started = std::time::Instant::now();
        while !is_there(reel) && started.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        is_there(reel)
    };
    let montage = timeline(&plan);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut show = |at: f64| {
        let at = to_media_time(seconds(at));
        renderer.render(&montage, at, VIEW).unwrap();
    };
    // Конец показан, и начало выброшено.
    show(5.5);
    assert!(!is_there(2) && !is_there(3));
    // Кеш кадров узнаёт готовое по отпечаткам на секунды вперёд, и сама лента для этого не нужна.
    let posed = whole.posture_at(load, seconds(2.5), None).unwrap();
    assert_eq!(
        posed.posture,
        whole.posture_at(load, seconds(2.5), None).unwrap().posture
    );
    // Соседей показанного конца ещё могут возвращать, но об этом куске никто не просил.
    let asked = whole.course().next_wanted();
    assert!(
        !is_there(2) && asked.is_none_or(|first| first > 3),
        "{asked:?}"
    );
    show(2.5);
    show(2.6);
    assert!(comes(3), "вперёд");
    show(1.5);
    assert!(comes(0), "назад");
}

/// Главное обещание: состояние остаётся в видеопамяти. Сколько бы тел ни падало, процессору уходит одно и то же число
/// байтов: удары, рамка выделения и путь.
#[test]
fn the_processor_hears_as_much_about_a_thousand_bodies_as_about_fifty() {
    let told_about = |letters: usize| {
        let gpu = own_gpu();
        let mut stage = Stage::new();
        stage.works = SolidsWorks::new(gpu.clone(), Arc::new(|| {})).unwrap();
        // Длинный титр ложится строками.
        let lines: Vec<String> = (0..letters / 48).map(|_| "o".repeat(48)).collect();
        let spec = ClipSpec::text("T", &lines.join("\n"), range(0.0, 1.0));
        let solid = Physics::new(PhysicsRole::Solid);
        let title = stage.put(spec.with_physics(solid), [0.0; 2]);
        stage.restyle(title, |style| style.set_scale_axes(20.0, 20.0));
        let plan = stage.plan();
        let montage = timeline(&plan);
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        for at in [0.3, 0.6, 0.9] {
            let at = to_media_time(seconds(at));
            let frame = renderer.render(&montage, at, VIEW).unwrap();
            assert_eq!(frame.issues, vec![]);
        }
        // Мир досчитывают в фоне: сравнивать можно только целые.
        let whole = stage_of(&plan.bodies().unwrap()).unwrap();
        let posed = whole.posture_at(title, seconds(1.0), None).unwrap();
        assert_eq!(posed.posture.skeleton.parts(), letters);
        let window = plan.bodies().unwrap().unhurried();
        let started = std::time::Instant::now();
        let wait = |is_there: &dyn Fn() -> bool| {
            while !is_there() {
                assert!(started.elapsed().as_secs() < 20, "окно не дождалось");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        wait(&|| window.is_ready_until(seconds(1.0)));
        let drawn = gpu.told_processor();
        // Окно спрашивает о том же титре: путь и края частей.
        let moments = [seconds(0.5), seconds(0.9)];
        wait(&|| window.way_of(title, &moments).shown().is_some());
        wait(&|| window.rings_at(title, seconds(0.9)).shown().is_some());
        (drawn, gpu.told_processor() - drawn)
    };
    // Рамок в ответе шестнадцать, и на них буквы делятся поровну.
    let (few, many) = (told_about(48), told_about(960));
    assert!(few.0 > 0 && few.1 > 0);
    assert_eq!(few, many);
}

/// Мир считают один раз, во второй раз его находят готовым, а выброшенный кусок ленты считают заново — и обо всём этом сказано.
#[test]
fn physics_tells_what_it_counted_and_what_it_had_to_count_again() {
    let since = heard::journal().now();
    let mut stage = Stage::new();
    let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    stage.works = SolidsWorks::within(1, gpu(), Arc::new(|| {})).unwrap();
    let plan = stage.plan();
    let _bodies = plan.bodies();
    // Конец, начало и снова конец: места хватает на один кусок.
    for at in [5.5, 0.5, 5.5] {
        stage.look(load, at);
    }
    // Числа соседних миров в том же журнале другие: свой узнают по длине. Последний кусок показали раньше, чем мир досчитали до
    // конца, поэтому итога ждут.
    let ends_of_own = || {
        let steps = stage_of(&plan.bodies().unwrap()).unwrap();
        let steps = steps.course().progress().steps().len() as i64;
        let records = heard::records(since);
        let ends = records.iter().filter(|record| record.is(&COUNTED));
        // У мира, который соседняя проверка бросила, итога нет вовсе.
        let finished = ends.filter(|record| record.value("steps").is_some());
        let own = finished.filter(|record| heard::whole(record, "steps") == steps);
        own.map(|record| heard::whole(record, "result")).collect()
    };
    let deadline = Instant::now() + PATIENCE;
    let mut ends: Vec<i64> = ends_of_own();
    while !ends.contains(&(WorldIs::Counted as i64)) {
        assert!(Instant::now() < deadline, "{ends:?}");
        std::thread::sleep(Duration::from_millis(20));
        ends = ends_of_own();
    }
    let records = heard::records(since);
    let named = |label| records.iter().filter(move |record| record.is(label));
    assert!(named(&BROUGHT_BACK).count() > 0, "кусок вернули молча");

    let (_, asked) = heard::while_doing(|| stage.plan());
    let looked = asked.iter().filter(|record| record.is(&LOOKED));
    let worlds = looked.filter(|record| heard::whole(record, "cache") == Store::World as i64);
    let answers: Vec<_> = worlds
        .map(|record| (heard::whole(record, "hits"), heard::whole(record, "misses")))
        .collect();
    assert!(answers.contains(&(1, 0)), "{answers:?}");
    assert!(!answers.contains(&(0, 1)), "готовый мир назван промахом");
}

/// Видеокарту попросили другие — дальше не считают ни шага. Отпустили — считают.
#[test]
fn a_held_count_stands_still_and_goes_on() {
    let mut stage = Stage::new();
    stage.title("FALL", [0.0, -300.0]);
    let valve = stage.works.valve();
    valve.hold(true);
    let plan = stage.plan();
    let course = stage_of(&plan.bodies().unwrap()).unwrap().course().clone();
    let share = || course.progress().share();
    std::thread::sleep(Duration::from_millis(200));
    assert!(share() < f32::EPSILON);
    valve.hold(false);
    let started = Instant::now();
    // До конца не ждут: на занятой машине это минуты, а тронулся ли расчёт, видно сразу.
    while share() < f32::EPSILON {
        assert!(started.elapsed() < Duration::from_secs(60), "так и стоит");
        std::thread::sleep(Duration::from_millis(1));
    }
}
