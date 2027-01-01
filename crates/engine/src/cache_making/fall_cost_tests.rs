//! Во что обходятся готовые кадры долгого падения.
//!
//! Печатает строку JSON на каждое падение. Физика отдельно, без записи роликов, — где угодно: сколько ждут её куски подряд и сколько стоило бы считать падение с начала для каждого:
//!
//! `cargo test --release -p engine --lib fall_cost_of_physics -- --ignored --nocapture`
//!
//! Целиком, вместе с записью, — на видеокарте с кодером. Кодер в процессе один, поэтому за раз мерят одно падение. Ролики ложатся во временную папку кеша, и второй раз мерить можно,
//! только очистив её:
//!
//! `FASTICREATOR_FALL_SECONDS=60 cargo test --release -p engine --lib fall_cost_of_films -- --ignored --nocapture`
//!
//! `FASTICREATOR_FALL_SECONDS=10,60` — сколько секунд падают, `FASTICREATOR_FALL_LETTERS=200` — сколько букв.
#![allow(clippy::unwrap_used)]
use super::{
    frames::{assembled, make},
    helper::Orders,
    task::{FramesTask, OpenMontage},
};
use crate::{
    ahead::frames::FramesShelf,
    format_trials::FormatTrials,
    model::{
        physics::{Physics, PhysicsKnob, PhysicsRole},
        project::{ClipSpec, Project, TrackKind},
        time::{Time, TimeRange},
    },
    shelves::{FootageLooks, Shelves},
    test_support::DirectEdits as _,
};
use media_engine::{
    films::{FilmQuality, FilmStyle},
    stacks::StackGrid,
    timeline::Timeline,
};
use std::time::{Duration, Instant};

/// Число или список чисел из окружения.
fn asked<Number: std::str::FromStr>(name: &str, usual: &str) -> Vec<Number> {
    let text = std::env::var(name).unwrap_or_else(|_| usual.to_owned());
    let numbers = text.split(',').map(|own| own.trim().parse().ok().unwrap());
    numbers.collect()
}

/// Прыгучие буквы сыплются на пол кадра и не засыпают до самого конца.
fn falling(seconds: f64) -> Project {
    let letters: usize = asked("FASTICREATOR_FALL_LETTERS", "200")[0];
    let mut film = Project::new(Default::default());
    let track = film.add_track(TrackKind::Text, "T");
    let row = "FASTICREATOR FALLS AND FALLS";
    let text: String = row.chars().cycle().take(letters).collect();
    let lines: Vec<_> = text.as_bytes().chunks(row.len()).collect();
    let lines = lines.iter().map(|line| std::str::from_utf8(line).unwrap());
    let text = lines.collect::<Vec<_>>().join("\n");
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(seconds).unwrap()).unwrap();
    let title = ClipSpec::text("T", &text, range);
    let title = title.with_physics(Physics::new(PhysicsRole::Solid));
    let title = film.add_clip(track, title).unwrap();
    let bouncy = [(PhysicsKnob::Bounce.id(), 95.0.into())];
    film.set_physics_values(title, &bouncy.into()).unwrap();
    film
}

fn parts_of(timeline: &Timeline) -> std::ops::Range<i64> {
    0..StackGrid::of(timeline).count(timeline.duration)
}

fn listed(times: &[Duration]) -> String {
    let times = times.iter();
    let times = times.map(|time| format!("{:.3}", time.as_secs_f64()));
    times.collect::<Vec<_>>().join(",")
}

fn whole(times: &[Duration]) -> f64 {
    times.iter().sum::<Duration>().as_secs_f64()
}

fn montages() -> impl Iterator<Item = (f64, OpenMontage)> {
    let lengths: Vec<f64> = asked("FASTICREATOR_FALL_SECONDS", "10,60");
    lengths.into_iter().map(|seconds| {
        let shelves = Shelves::of_system(FootageLooks::usual());
        let montage = OpenMontage::of(&falling(seconds), &shelves).unwrap();
        (seconds, montage)
    })
}

/// Без записи: сколько ждут физику каждого куска.
#[test]
#[ignore = "замер"]
fn fall_cost_of_physics() {
    let gpu = media_engine::test_support::gpu();
    for (seconds, montage) in montages() {
        let orders = Orders::default();
        let assemble = || assembled(&gpu, &montage, &orders).unwrap();
        // `forgets` — перед каждым куском всё собирают и считают заново.
        let [one, every] = [false, true].map(|forgets| {
            let mut kept = assemble();
            let parts = parts_of(&kept.timeline);
            let times = parts.map(|part| {
                let started = Instant::now();
                if forgets {
                    kept = assemble();
                }
                let timeline = &kept.timeline;
                let part = StackGrid::of(timeline).range(part, timeline.duration);
                let physics = kept.physics_over(part);
                while !physics.is_counted() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                started.elapsed()
            });
            times.collect::<Vec<_>>()
        });
        println!(
            r#"{{"what":"physics","fall_s":{seconds},"once_s":{:.3},"every_part_s":{:.3},"once":[{}],"every_part":[{}]}}"#,
            whole(&one),
            whole(&every),
            listed(&one),
            listed(&every)
        );
    }
}

/// То же, что делает «Prepare now»: физика, рисование и запись роликов одним кодером.
#[test]
#[ignore = "замер: нужен кодер видеокарты, и процесс свой"]
fn fall_cost_of_films() {
    let gpu = media_engine::test_support::gpu();
    let style = FilmStyle {
        format: FormatTrials::of_card(&gpu.card()).best(),
        quality: FilmQuality::High,
    };
    let (seconds, montage) = montages().last().unwrap();
    let orders = Orders::default();
    let (size, parts) = {
        let timeline = assembled(&gpu, &montage, &orders).unwrap().timeline;
        (timeline.canvas, parts_of(&timeline))
    };
    let mut studio = None;
    let times = parts.map(|part| {
        let started = Instant::now();
        let look = (size, style);
        let task = FramesTask::of_part(montage.clone(), FramesShelf::Playback, part, look);
        make(&gpu, &task, &mut studio, &orders, &mut |_| ()).unwrap();
        started.elapsed()
    });
    let times: Vec<_> = times.collect();
    studio.unwrap().finish().unwrap();
    println!(
        r#"{{"what":"films","fall_s":{seconds},"whole_s":{:.3},"parts":[{}]}}"#,
        whole(&times),
        listed(&times)
    );
}
