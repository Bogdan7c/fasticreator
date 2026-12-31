//! Расчёт сорвался: какому времени после этого верить нельзя.
#![allow(clippy::unwrap_used)]
use super::{
    on_purpose,
    tests::{Stage, choice, look_in, range, seconds},
    track::REEL_STEPS,
    works::SolidsWorks,
};
use crate::{
    model::{
        ids::ClipId,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        physics::{Bodies, Physics, PhysicsKnob, PhysicsRole},
        project::{ClipSpec, MediaPlace, NewTrackPlace, PHYSICS_STEPS, Speed},
        time::{TICKS_PER_SECOND, Time},
    },
    plan::PlaybackPlan,
    test_support::{DirectEdits as _, TempDir},
    timeline::{Falls, to_media_time},
};
use media_engine::{
    test_support::gpu,
    time::{MediaRange, MediaTime},
    timeline::Reckoning as _,
};
use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(20);

/// Буква падает с первой до седьмой секунды, а её мир срывается на шаге `breaks_at`.
fn broken(works: SolidsWorks, breaks_at: usize) -> Arc<dyn Bodies> {
    fallen(works, on_purpose::named(breaks_at), -300.0)
}

/// Буква с таким именем упала с этой высоты, как смогла. С прежней высоты падение взяли бы готовым: имени расчёт не видит.
fn fallen(works: SolidsWorks, name: String, from: f32) -> Arc<dyn Bodies> {
    dropped(works, name, from).0.bodies().unwrap()
}

fn dropped(works: SolidsWorks, name: String, from: f32) -> (PlaybackPlan, ClipId) {
    let mut stage = Stage::new();
    stage.works = works;
    let letter = ClipSpec::text(&name, "o", range(1.0, 7.0));
    let letter = letter.with_physics(Physics::new(PhysicsRole::Solid));
    let letter = stage.put(letter, [0.0, from]);
    // Титр обычно роняет буквы порознь, и сам он тогда стоит на месте.
    stage.set(letter, PhysicsKnob::Pieces, choice("whole"));
    let plan = stage.plan();
    // Удары ждут весь расчёт, чем бы он ни кончился.
    let bodies = plan.bodies().unwrap();
    bodies.strikes_of(letter, range(1.0, 7.0));
    (plan, letter)
}

fn works(room: u64) -> SolidsWorks {
    SolidsWorks::within(room, gpu(), Arc::new(|| {})).unwrap()
}

fn lost_by(bodies: &Arc<dyn Bodies>) -> Option<Range<Time>> {
    bodies.broken().map(|broken| broken.over)
}

/// Ждёт, пока потерянное время станет таким: ленту прибирает поток расчёта.
fn wait_for(bodies: &Arc<dyn Bodies>, is_it: impl Fn(&Range<Time>) -> bool) -> Range<Time> {
    let started = Instant::now();
    loop {
        if let Some(lost) = lost_by(bodies).filter(&is_it) {
            return lost;
        }
        assert!(started.elapsed() < PATIENCE, "{:?}", lost_by(bodies));
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Посчитанному верить можно, а дальше — нет, и до конца. Тела не собрались вовсе — нельзя всему времени, пока буква на экране.
#[test]
fn what_was_counted_before_the_break_still_holds() {
    let bodies = broken(works(u64::MAX), PHYSICS_STEPS as usize);
    let lost = wait_for(&bodies, |_| true);
    assert_eq!(lost.end, bodies.readiness().unwrap().end);
    // Мир начинается на шаг раньше самой буквы, а считают шаги порциями: последняя могла и перешагнуть названный.
    let earliest = seconds(2.0 - 1.0 / PHYSICS_STEPS as f64);
    assert!((earliest..seconds(4.0)).contains(&lost.start), "{lost:?}");

    let bodies = broken(works(u64::MAX), 0);
    let lost = wait_for(&bodies, |_| true);
    assert_eq!(lost, seconds(1.0)..seconds(7.0));
}

/// Рисование берёт прошлый шаг и нынешний, а следующего не ждёт. Поэтому до первого несосчитанного поза та же, что у целого расчёта, а с него
/// уже нет.
#[test]
fn everything_is_right_until_the_first_missing_step() {
    let (whole, letter) = dropped(works(u64::MAX), "Гость".to_owned(), -300.0);
    // Мир срывается, пока буква ещё летит: у лежащей позы не отличить.
    let (torn, _) = dropped(works(u64::MAX), on_purpose::named(4), -300.0);
    let lost = wait_for(&torn.bodies().unwrap(), |_| true);
    let place = |plan: &PlaybackPlan, at: Time| look_in(plan, letter, at.as_secs_f64()).0.y;
    let before = Time::from_ticks(lost.start.ticks() - TICKS_PER_SECOND / 100_000);
    let [right, shown] = [&whole, &torn].map(|plan| place(plan, before));
    assert!((right - shown).abs() < 1e-3, "{right} и {shown}");
    let later = Time::from_ticks(lost.start.ticks() + TICKS_PER_SECOND / PHYSICS_STEPS * 3);
    let [right, shown] = [&whole, &torn].map(|plan| place(plan, later));
    assert!(right > shown + 1.0, "{right} и {shown}, {lost:?}");

    let falls = Falls::of(torn.bodies().unwrap());
    let film = |end: Time| MediaRange::new(MediaTime::ZERO, to_media_time(end));
    assert_eq!(falls.broken_within(film(lost.start)), None);
    let next = Time::from_ticks(lost.start.ticks() + 1);
    assert!(falls.broken_within(film(next)).is_some());
}

/// Ленте не хватило места, и её начало выбросили уже после сбоя. Вернуть его некому, и верить ему тоже нельзя.
#[test]
fn a_reel_thrown_out_after_the_break_is_lost_too() {
    let breaks_at = REEL_STEPS * 5;
    let bodies = broken(works(1), breaks_at);
    let far = seconds(1.0 + (breaks_at - REEL_STEPS) as f64 / PHYSICS_STEPS as f64);
    wait_for(&bodies, |lost| lost.start < far);
}

/// Поток расчёта упал посреди работы. Недосчитанному миру верить нельзя, а заказанному после падения — тем более. Досчитанное раньше цело.
#[test]
fn a_crash_of_the_thread_breaks_everything_that_was_not_counted() {
    let works = works(u64::MAX);
    let good = fallen(works.clone(), "Гость".to_owned(), -300.0);
    let whole = good.readiness().unwrap();
    assert!(whole.ready >= whole.end);
    let crashed = fallen(
        works.clone(),
        on_purpose::crash(PHYSICS_STEPS as usize),
        -200.0,
    );
    let lost = lost_by(&crashed).expect("поток упал, а расчёт назван удавшимся");
    assert_eq!(lost.end, crashed.readiness().unwrap().end);
    let late = fallen(works, "Опоздавший".to_owned(), -100.0);
    assert_eq!(lost_by(&late), Some(seconds(1.0)..seconds(7.0)));
    assert_eq!(lost_by(&good), None, "досчитанное цело");
}

/// Логотип держит букву, а файл его испорчен: без него она упала бы мимо. Раньше его просто считали прозрачным.
#[test]
fn an_obstacle_without_a_silhouette_is_a_failure() {
    let folder = TempDir::new("silhouette");
    let file = folder.file("logo.png");
    std::fs::write(&file, "не картинка").unwrap();
    let mut stage = Stage::new();
    let picture = MediaStreams::only(MediaKind::Video);
    let source =
        MediaSourceSpec::new("logo.png", picture, seconds(60.0)).with_path(file.to_str().unwrap());
    let source = stage.project.add_source(source.into_still_image()).unwrap();
    let logo = ClipSpec::media("Лого", source, range(1.0, 7.0), Time::ZERO, Speed::NORMAL);
    let logo = logo.with_physics(Physics::new(PhysicsRole::Obstacle));
    let place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    stage.project.insert_media(logo, place).unwrap();
    let letter = ClipSpec::text("Буква", "o", range(1.0, 7.0));
    let letter = letter.with_physics(Physics::new(PhysicsRole::Solid));
    stage.put(letter, [0.0, -300.0]);
    let bodies = stage.plan().bodies().unwrap();
    assert_eq!(wait_for(&bodies, |_| true), seconds(1.0)..seconds(7.0));
}
