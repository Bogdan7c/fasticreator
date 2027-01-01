//! Замер окна на тысячах клипов: сколько процессор тратит на кадр в покое, под мышью и с открытой панелью ветки. Пределов здесь не
//! утверждают: числа зависят от машины, их чередует с прежней сборкой и судит `tools/budgets`.
//!
//! `cargo test --release -p fasticreator --bin fasticreator window_cost -- --ignored --nocapture --test-threads=1`
#[path = "../../crates/engine/src/cache_making/cost_tests/clock.rs"]
#[expect(dead_code, reason = "часы общие с замером движка, окну нужна половина")]
mod clock;

use super::{
    tests::{raw_input, run_frame_output},
    variant_panel_tests::{fading, make, open_changes},
    *,
};
use crate::{
    app::editing_tests::Window,
    model::{
        media::{MediaSourceSpec, MediaStreams},
        project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed},
        time::{Time, TimeRange},
    },
    test_support::DirectEdits,
};
use clock::{Answer, Clock};
use egui::{Context, Event, Pos2};
use std::time::Instant;

/// Роликов со своим звуком: клипов вдвое больше.
const PAIRS: u32 = 1_500;
const FRAMES: usize = 200;

/// Полторы тысячи роликов встык.
pub(super) fn thousands_of_clips() -> Project {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let seconds = |seconds: u32| Time::from_ticks(35_280_000 * i64::from(seconds));
    let source = MediaSourceSpec::new("talk.mp4", streams, seconds(20));
    let media = project
        .add_source(source.with_path("/tmp/talk.mp4"))
        .unwrap();
    let mut place = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    for index in 0..PAIRS {
        let range = TimeRange::new(seconds(index * 3), seconds(index * 3 + 3)).unwrap();
        let spec = ClipSpec::media("talk.mp4", media, range, Time::ZERO, Speed::NORMAL);
        let inserted = project.insert_media(spec, place).unwrap();
        place = MediaPlace::Track(inserted.main.track);
    }
    project
}

#[test]
#[ignore = "замер, а не проверка"]
fn window_cost() {
    let clock = Clock::from_environment();
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), thousands_of_clips());
    let context = Context::default();
    let mut time = 0.0;
    let mut frame = |events: Vec<Event>| {
        time += 1.0 / 60.0;
        let output = run_frame_output(&context, &mut app, raw_input(events, time));
        std::hint::black_box(context.tessellate(output.shapes, output.pixels_per_point));
    };
    (0..30).for_each(|_| frame(Vec::new()));
    let mut answer = Answer::about("window");
    answer.times("still", clock.timed(FRAMES, |_| frame(Vec::new())));
    let over_clips = |number: usize| Pos2::new(300.0 + (number * 7 % 900) as f32, 510.0);
    let pointer = |number| frame(vec![Event::PointerMoved(over_clips(number))]);
    answer.times("pointer", clock.timed(FRAMES, pointer));
    answer.print();
}

/// Окно, где управлений больше всего: образцовый проект и клип с открытым инспектором. Дерева доступности никто не читает, как и у человека без чтеца
/// экрана, поэтому имена языка на управлениях не должны стоить ничего.
#[test]
#[ignore = "замер, а не проверка"]
fn window_cost_beside_the_inspector() {
    let clock = Clock::from_environment();
    let project = operations::demo::Demo::new().project;
    let clips = project.tracks().iter().flat_map(|track| track.clips());
    let pictures: Vec<_> = clips.filter(|clip| clip.has_picture()).collect();
    let clip = pictures[0].id();
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    app.state.select_clip(clip);
    let context = Context::default();
    let mut time = 0.0;
    let mut frame = |_| {
        time += 1.0 / 60.0;
        let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), time));
        std::hint::black_box(output);
    };
    (0..30).for_each(&mut frame);
    let mut answer = Answer::about("inspector");
    answer.times("still", clock.timed(FRAMES * 5, &mut frame));
    answer.print();
}

/// То же окно с веткой, где поменяли каждый ролик: панель ветки закрыта и открыта. Прежняя сборка веток не знала.
#[test]
#[ignore = "замер, а не проверка"]
fn window_cost_beside_a_branch() {
    let clock = Clock::from_environment();
    let mut window = Window::new();
    window
        .app()
        .replace_document(thousands_of_clips(), DocumentOrigin::New);
    window.settle();
    make(&mut window, "Bright");
    let tracks = window.app().document().tracks().iter();
    let videos = tracks.flat_map(|track| track.clips()).step_by(2);
    let videos: Vec<_> = videos.map(|clip| clip.id()).collect();
    let fades = videos.into_iter().map(|clip| fading(clip, 40.0));
    fades.for_each(|fade| window.app().apply_command(fade));
    window.settle();
    let mut answer = Answer::about("branches");
    let mut watch = |window: &mut Window, name: &str| {
        let frames = clock.timed(FRAMES, |_| {
            window.harness.step();
        });
        answer.times(name, frames);
    };
    watch(&mut window, "closed");
    let opened = Instant::now();
    open_changes(&mut window, "Bright");
    let opened = clock.since(opened);
    watch(&mut window, "open");
    answer.times("open_first", vec![opened]);
    answer.print();
}
