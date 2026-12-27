//! Плавные кадры в настоящем окне: выбрать, дождаться, поменять мнение.
use super::super::editing_tests::Window;
use crate::test_support::DirectEdits;
use crate::{
    cache_making::{CacheEvent, CacheTask, Stop},
    editor::DocumentOrigin,
    model::{
        ids::ClipId,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Project, Speed, TrackKind},
        settings::{FrameRate, FrameSize, ProjectSettings},
        speed_curve::FrameFill,
        time::{Time, TimeRange},
    },
    state::player::TransportAction,
    test_support::TempDir,
};
use egui::Vec2;
use egui_kittest::kittest::Queryable as _;
use media_engine::smooth::SmoothPart;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Окно с выделенным роликом на две секунды: 30 кадров в секунду при 30 в проекте.
pub(in crate::app) fn opened(folder: &TempDir, speed: f32) -> (Window, ClipId) {
    opened_file(folder, speed, None)
}

/// `size` — размер кадра файла, если проверке он важен.
pub(in crate::app) fn opened_file(
    folder: &TempDir,
    speed: f32,
    size: Option<FrameSize>,
) -> (Window, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1360.0, 1700.0));
    // Что внутри файла, здесь никто не читает: важно, что он есть.
    let path = folder.path().join("street.mp4");
    std::fs::write(&path, "видео").unwrap();
    let mut project = Project::new(ProjectSettings::default());
    let streams = MediaStreams::only(MediaKind::Video);
    let rate = FrameRate::whole(30).unwrap();
    let mut file = MediaSourceSpec::new("street.mp4", streams, seconds(20.0))
        .with_frame_rate(rate)
        .with_path(path.to_str().unwrap());
    if let Some(size) = size {
        file = file.with_video_frame_size(size);
    }
    let media = project.add_source(file).unwrap();
    let video = project.add_track(TrackKind::Video, "V1");
    let range = TimeRange::new(seconds(0.0), seconds(2.0)).unwrap();
    let speed = Speed::from_multiplier(speed).unwrap();
    let clip = ClipSpec::media("street.mp4", media, range, Time::ZERO, speed);
    let clip = project.add_clip(video, clip).unwrap();
    window
        .app()
        .playback
        .keep_smooth_frames_in(folder.path().join("smooth"));
    window.app().replace_document(project, DocumentOrigin::New);
    window.app().state.select_clip(clip);
    window.settle();
    (window, clip)
}

pub(in crate::app) fn wait(window: &mut Window) {
    let settings = window.app().workspace().settings().render_cache;
    let pause = settings.start_after().as_secs_f64();
    let now = |window: &Window| window.harness.ctx.input(|input| input.time);
    let start = now(window);
    while now(window) <= start + pause {
        window.harness.step();
    }
    window.settle();
}

/// Последний кусок, который попросили нарисовать.
pub(in crate::app) fn ordered(window: &mut Window) -> Option<SmoothPart> {
    let maker = window.app().fake_cache_maker.state();
    maker.started.iter().rev().find_map(|task| match task {
        CacheTask::Smooth { part, .. } => Some(part.clone()),
        _ => None,
    })
}

#[test]
fn smooth_frames_are_drawn_when_edits_calm_down_and_the_clip_says_so() {
    let folder = TempDir::new("smooth-desk");
    let (mut window, clip) = opened(&folder, 0.5);
    window.click("Smooth");
    let document = window.harness.state().document();
    let rendering = document.clip(clip).unwrap().speed_rendering();
    assert_eq!(rendering.frames, FrameFill::Smooth);
    window.harness.get_by_label("Drawing smooth frames… 0%");
    assert!(ordered(&mut window).is_none(), "правка только что была");
    wait(&mut window);
    let part = ordered(&mut window).expect("рисовать пора");
    assert_eq!(part.frames.len(), 60, "две секунды по тридцать");

    // Воспроизведение важнее: помощник ждёт.
    let play = TransportAction::TogglePlayback;
    window.app().apply_transport_action(play);
    window.settle();
    assert!(window.app().fake_cache_maker.state().is_held);
    window.app().apply_transport_action(play);
    window.settle();

    window.app().fake_cache_maker.state().events = vec![CacheEvent::Progress(0.5)];
    window.settle();
    window.harness.get_by_label("Drawing smooth frames… 50%");
    let shelf = window.app().playback.shelves().smooth.clone();
    shelf.keep_unpainted(&part).unwrap();
    window.app().fake_cache_maker.state().events = vec![CacheEvent::Ended(Ok(()))];
    window.settle();
    assert!(window.harness.query_by_label_contains("Drawing").is_none());
    let count = window.app().fake_cache_maker.state().started.len();
    wait(&mut window);
    let drawn = window.app().fake_cache_maker.state();
    let again = drawn.started[count..].iter();
    let again = again.filter(|task| matches!(task, CacheTask::Smooth { .. }));
    assert_eq!(again.count(), 0, "готовое второй раз не рисуют");
}

/// На обычной скорости выбор есть, только если у файла меньше кадров, чем у проекта.
#[test]
fn a_clip_with_enough_frames_has_nothing_to_choose() {
    let folder = TempDir::new("smooth-choice");
    let (mut window, _) = opened(&folder, 1.0);
    assert!(window.harness.query_by_label("Smooth").is_none());
    let settings = window.app().document().settings();
    let settings = settings.with_frame_rate(FrameRate::whole(60).unwrap());
    window
        .app()
        .apply_actions(vec![crate::editor::EditorAction::Command(
            crate::editor::EditorCommand::SetProjectSettings { settings },
        )]);
    window.settle();
    assert!(window.harness.query_by_label("Blend").is_none());
    window.click("Smooth");
    wait(&mut window);
    let part = ordered(&mut window).expect("рисовать пора");
    assert_eq!(
        part.frames.len(),
        90,
        "за раз рисуют не всё: две секунды по шестьдесят"
    );
}

#[test]
fn a_file_that_cannot_be_smoothed_is_left_alone() {
    let folder = TempDir::new("smooth-failed");
    let (mut window, _) = opened(&folder, 0.5);
    window.click("Smooth");
    wait(&mut window);
    assert!(ordered(&mut window).is_some());
    let reason = "Transparent".to_owned();
    window.app().fake_cache_maker.state().events = vec![CacheEvent::Ended(Err(Stop::from(reason)))];
    window.settle();
    window
        .harness
        .get_by_label("Smooth frames cannot be drawn for this file, so neighbors are mixed.");
    // Передумали: рисовать больше нечего.
    window.click("Repeat");
    assert!(
        window
            .harness
            .query_by_label_contains("Smooth frames")
            .is_none()
    );
}
