//! Во что обходятся готовые кадры долгого падения: когда все куски подряд рисует один помощник и когда на каждый кусок заводят нового.
//!
//! Печатает строку JSON на каждое падение. Физика отдельно, без записи роликов, — где угодно:
//!
//! `cargo test --release -p engine fall_cost_of_physics -- --ignored --nocapture`
//!
//! Целиком, вместе с записью, — на видеокарте с кодером. Ролики ложатся во временную папку, и второй раз подряд мерить можно, только очистив её:
//!
//! `cargo test --release -p engine fall_cost_of_films -- --ignored --nocapture`
//!
//! `FASTICREATOR_FALL_SECONDS=10,60` — сколько секунд падают, `FASTICREATOR_FALL_LETTERS=200` — сколько букв.
#![allow(clippy::unwrap_used)]
use super::{
    frames::{Scene, assembled, make},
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
    Gpu,
    films::{FilmQuality, FilmStyle},
    stacks::StackGrid,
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

/// Сколько занял каждый кусок. `forgets` — перед каждым всё собирают и считают заново.
fn spent(
    montage: &OpenMontage,
    gpu: &Gpu,
    forgets: bool,
    draws: &mut dyn FnMut(i64, &mut Option<Scene>),
) -> Vec<Duration> {
    let mut kept = None;
    let timeline = assembled(gpu, montage, &Orders::default())
        .unwrap()
        .timeline;
    let parts = StackGrid::of(&timeline).count(timeline.duration);
    drop(timeline);
    let times = (0..parts).map(|part| {
        let started = Instant::now();
        if forgets {
            kept = None;
        }
        draws(part, &mut kept);
        started.elapsed()
    });
    times.collect()
}

fn told(what: &str, seconds: f64, times: [Vec<Duration>; 2]) {
    let whole = times.each_ref().map(|times| {
        let whole: Duration = times.iter().sum();
        whole.as_secs_f64()
    });
    let parts = times.map(|times| {
        let times = times
            .iter()
            .map(|time| format!("{:.3}", time.as_secs_f64()));
        times.collect::<Vec<_>>().join(",")
    });
    println!(
        r#"{{"what":"{what}","fall_s":{seconds},"one_helper_s":{:.3},"new_helpers_s":{:.3},"one_helper":[{}],"new_helpers":[{}]}}"#,
        whole[0], whole[1], parts[0], parts[1]
    );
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
        let times = [false, true].map(|forgets| {
            spent(&montage, &gpu, forgets, &mut |part, kept| {
                let orders = Orders::default();
                let scene = Scene::of(&gpu, &montage, kept, &orders).unwrap();
                while !scene.is_counted(part) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            })
        });
        told("physics", seconds, times);
    }
}

/// То же, что делает «Prepare now»: физика, рисование и запись роликов.
#[test]
#[ignore = "замер: нужен кодер видеокарты"]
fn fall_cost_of_films() {
    let gpu = media_engine::test_support::gpu();
    let format = FormatTrials::of_card(&gpu.card()).best();
    let style = FilmStyle {
        format,
        quality: FilmQuality::High,
    };
    for (seconds, montage) in montages() {
        let size = assembled(&gpu, &montage, &Orders::default())
            .unwrap()
            .timeline
            .canvas;
        let times = [false, true].map(|forgets| {
            // Готовый кусок второй раз не пишут, поэтому полки у двух способов разные.
            let shelf = if forgets {
                FramesShelf::Originals
            } else {
                FramesShelf::Playback
            };
            spent(&montage, &gpu, forgets, &mut |part, kept| {
                let task = FramesTask::of_part(montage.clone(), shelf, part, (size, style));
                let orders = Orders::default();
                make(&gpu, &task, kept, &orders, &mut |_| ()).unwrap();
            })
        });
        told("films", seconds, times);
    }
}
