//! Кнопка Original в настоящем окне: берёт нужный отрезок, ничего не портит и уходит сама.
use super::*;
use crate::{
    app::{
        cache_stand::{does, ends, until},
        editing_tests::Window,
        frames_desk::tests::Bench,
    },
    cache_making::Stop,
    editor::EditorCommand,
    engine::cache_kind::CacheKind,
    model::time::Time,
};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    films::FilmQuality,
    playback::{PlaybackPhase, ReadyFrames},
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn checked(window: &mut Window) -> Option<OriginalsCheck> {
    window.app().state.originals
}

fn says(window: &mut Window, words: &str) {
    until(window, words, |window| {
        window.harness.query_by_label(words).is_some()
    });
}

fn device(window: &mut Window) -> crate::engine::fake::FakePlayback {
    window.app().fake_playback.clone().unwrap()
}

#[test]
fn one_click_shows_the_range_at_full_size_and_plays_it_when_ready() {
    let mut bench = Bench::new("originals-range");
    let size = bench.window.app().document().settings().frame_size();
    bench.window.seek(3.5);
    bench.window.press(Modifiers::NONE, Key::I);
    bench.window.seek(6.5);
    bench.window.press(Modifiers::NONE, Key::O);
    bench.window.seek(0.0);
    let undo = bench.window.app().controller.revision();
    bench.window.click("Original");
    bench.window.settle();
    let check = checked(&mut bench.window).unwrap();
    assert_eq!(
        check.range,
        TimeRange::new(seconds(3.5), seconds(6.5)).unwrap()
    );
    // Плейхед встал в отрезок, и кадр рисуется целиком, из исходников.
    let playhead = bench.window.app().state.player.playhead();
    assert_eq!(playhead, seconds(3.5));
    let device = device(&mut bench.window);
    assert_eq!(device.state().output.width, size.width());
    assert!(matches!(
        device.state().sources.frames,
        ReadyFrames::WhilePlaying(_)
    ));
    assert_eq!(bench.window.app().controller.revision(), undo);
    bench.window.harness.get_by_label("Original · rendering 0%");
    // Ждать, пока стихнут правки, незачем: попросили прямо сейчас.
    let task = bench.finish();
    assert_eq!((task.part, task.shelf), (1, FramesShelf::Originals));
    let print = task
        .print()
        .expect("монтаж на экране, и отпечаток известен");
    assert_eq!(task.order(print).size.width, size.width());
    assert_eq!(task.style.quality, FilmQuality::High);
    says(&mut bench.window, "Original · rendering 50%");
    assert_eq!(device.state().phase, PlaybackPhase::Paused);
    assert_eq!(bench.finish().part, 2);
    until(&mut bench.window, "показа", |window| {
        checked(window).is_some_and(|check| check.work == OriginalsWork::Ready)
    });
    assert_eq!(device.state().phase, PlaybackPhase::Playing, "играет само");

    bench.window.click("Original");
    bench.window.settle();
    assert_eq!(checked(&mut bench.window), None);
    assert_eq!(device.state().sources.frames, ReadyFrames::Ignored);

    // Монтаж поправили уже после проверки: её ролики устарели, и уборка об этом знает.
    let mark = |bench: &Bench, print| bench.film(FramesShelf::Originals, print).join("outdated");
    assert!(!mark(&bench, print).exists());
    bench.window.seek(4.0);
    bench.window.press(Modifiers::ALT, Key::CloseBracket);
    let mark = mark(&bench, print);
    until(&mut bench.window, "пометки", |_| mark.exists());
}

#[test]
fn an_edit_returns_the_usual_picture() {
    let mut bench = Bench::new("originals-edit");
    bench.window.seek(4.0);
    bench.window.click("Original");
    bench.window.settle();
    assert!(checked(&mut bench.window).is_some());
    bench.draws();
    bench.window.press(Modifiers::CTRL, Key::B);
    assert_eq!(checked(&mut bench.window), None);
    // Писать больше не для кого.
    until(&mut bench.window, "помощник ушёл", |window| {
        window.app().fake_cache_maker.state().dropped == 1
    });
}

#[test]
fn without_a_range_it_takes_the_clip_or_the_moment() {
    let mut bench = Bench::new("originals-choice");
    // Ничего не выделено: шесть секунд вокруг плейхеда, а у края — сдвинутые внутрь монтажа.
    bench.window.app().state.clear_selection();
    bench.window.seek(7.0);
    bench.window.click("Original");
    bench.window.settle();
    let range = checked(&mut bench.window).unwrap().range;
    assert_eq!(range, TimeRange::new(seconds(2.0), seconds(8.0)).unwrap());
    bench.window.click("Original");
    // Выделен клип: берётся он.
    bench.window.seek(4.0);
    bench.window.press(Modifiers::CTRL, Key::B);
    let clip = bench.window.app().document().tracks()[0].clips()[0].id();
    bench.window.app().state.select_clip(clip);
    bench.window.click("Original");
    bench.window.settle();
    let range = checked(&mut bench.window).unwrap().range;
    assert_eq!(range, TimeRange::new(Time::ZERO, seconds(4.0)).unwrap());
}

#[test]
fn a_failure_is_said_and_the_picture_stays_live() {
    let mut bench = Bench::new("originals-failure");
    bench.window.seek(1.0);
    bench.window.press(Modifiers::NONE, Key::O);
    bench.window.seek(0.0);
    bench.window.click("Original");
    bench.window.settle();
    bench.draws();
    ends(&mut bench.window, Err(Stop::from("No space".to_owned())));
    // Формат проверен и исправен: дело не в нём.
    ends(&mut bench.window, Ok(()));
    says(&mut bench.window, "Original · live");
    let started = bench.maker().started.len();
    bench.wait();
    assert_eq!(
        bench.maker().started.len(),
        started,
        "второй раз не пробуют"
    );
}

/// Монтаж поправили и тут же нажали Original. Прежний план говорит, что всё готово, но он о другом монтаже: показывать ещё нечего.
#[test]
fn a_plan_of_the_montage_before_the_edit_is_not_believed() {
    let mut bench = Bench::new("originals-stale");
    bench.window.seek(0.5);
    bench.window.press(Modifiers::NONE, Key::I);
    bench.window.seek(2.5);
    bench.window.press(Modifiers::NONE, Key::O);
    bench.window.click("Original");
    bench.window.settle();
    bench.finish();
    until(&mut bench.window, "показа", |window| {
        checked(window).is_some_and(|check| check.work == OriginalsWork::Ready)
    });
    bench.window.click("Original");
    bench.window.settle();
    let device = device(&mut bench.window);
    bench
        .window
        .app()
        .apply_transport_action(TransportAction::Pause);
    bench.window.settle();
    let app = bench.window.app();
    let clip = app.document().tracks()[0].clips()[0].id();
    let mut style = app.document().clip(clip).unwrap().style().clone();
    style.opacity = 50.0;
    app.apply_command(EditorCommand::SetClipStyle { clip, style });
    app.toggle_originals();
    bench.window.harness.step();
    let work = checked(&mut bench.window).unwrap().work;
    assert!(matches!(work, OriginalsWork::Rendering(_)), "{work:?}");
    assert_ne!(device.state().phase, PlaybackPhase::Playing);
    bench.finish();
    until(&mut bench.window, "показа", |window| {
        checked(window).is_some_and(|check| check.work == OriginalsWork::Ready)
    });
}

/// Кадры посчитаны все, а файл ещё дописывают. Играть с диска пока нечего.
#[test]
fn everything_counted_is_not_everything_written() {
    let mut bench = Bench::new("originals-written");
    bench.window.seek(0.5);
    bench.window.press(Modifiers::NONE, Key::I);
    bench.window.seek(2.5);
    bench.window.press(Modifiers::NONE, Key::O);
    bench.window.click("Original");
    bench.window.settle();
    bench.draws();
    does(&mut bench.window, 1.0);
    says(&mut bench.window, "Original · rendering 100%");
    let work = checked(&mut bench.window).unwrap().work;
    assert_eq!(work, OriginalsWork::Rendering(1.0));
    let device = device(&mut bench.window);
    assert_ne!(device.state().phase, PlaybackPhase::Playing);
    bench.finish();
    until(&mut bench.window, "показа", |window| {
        checked(window).is_some_and(|check| check.work == OriginalsWork::Ready)
    });
}

/// Отрезок доиграл и должен пойти сначала, а кадров на полке уже нет. Повтор ждёт готового так же, как и первый запуск, и начинается сам.
#[test]
fn a_repeat_waits_for_what_was_cleared() {
    let mut bench = Bench::new("originals-repeat");
    bench.window.seek(0.5);
    bench.window.press(Modifiers::NONE, Key::I);
    bench.window.seek(2.5);
    bench.window.press(Modifiers::NONE, Key::O);
    bench.window.click("Original");
    bench.window.settle();
    let task = bench.finish();
    let device = device(&mut bench.window);
    until(&mut bench.window, "показа", |_| {
        device.state().phase == PlaybackPhase::Playing
    });
    let print = task.print().unwrap();
    std::fs::remove_dir_all(bench.film(FramesShelf::Originals, print)).unwrap();
    let known = bench.window.app().engine_ports.ahead().clone();
    known.cleared(CacheKind::Originals);
    until(&mut bench.window, "конца отрезка", |_| {
        device.state().phase != PlaybackPhase::Playing
    });
    bench.finish();
    until(&mut bench.window, "повтора", |_| {
        device.state().phase == PlaybackPhase::Playing
    });
}

/// Готовность пересчитывают в своём потоке, и до ответа о ней никто не знает. Прежнее «готово» здесь не повторяют: полку могли и почистить.
#[test]
fn readiness_is_not_claimed_while_it_is_counted_again() {
    let mut bench = Bench::new("originals-recount");
    bench.window.seek(0.5);
    bench.window.press(Modifiers::NONE, Key::I);
    bench.window.seek(2.5);
    bench.window.press(Modifiers::NONE, Key::O);
    bench.window.click("Original");
    bench.window.settle();
    bench.finish();
    let is_ready =
        |window: &mut Window| checked(window).is_some_and(|own| own.work == OriginalsWork::Ready);
    until(&mut bench.window, "готовности", is_ready);
    let known = bench.window.app().engine_ports.ahead().clone();
    // Поток планов придержан: иначе на занятой машине пересчёт кончался раньше, чем окно успевало нарисовать кадр.
    let gate = known.frames.planning_gate();
    let held = gate.lock().unwrap();
    known.cleared(CacheKind::Originals);
    bench.window.harness.step();
    assert!(known.frames.settled().is_none(), "пересчёт не придержан");
    assert!(
        !is_ready(&mut bench.window),
        "готовым назвали непосчитанное"
    );
    drop(held);
    until(&mut bench.window, "готовности", is_ready);
}

/// Проверяемый отрезок повторяется, а человек начал говорить внутри него. Край отрезка — не конец фразы: монтаж играет дальше, и запись идёт. После неё отрезок прежний и сам не
/// включается.
#[test]
fn a_repeated_range_does_not_cut_the_speaker_off() {
    let mut bench = Bench::new("originals-voice");
    bench.window.seek(0.5);
    bench.window.press(Modifiers::NONE, Key::I);
    bench.window.seek(2.5);
    bench.window.press(Modifiers::NONE, Key::O);
    bench.window.click("Original");
    bench.window.settle();
    bench.finish();
    let device = device(&mut bench.window);
    until(&mut bench.window, "показа", |_| {
        device.state().phase == PlaybackPhase::Playing
    });
    let folder = crate::test_support::TempDir::new("originals-voice");
    let app = bench.window.app();
    app.data_folder = Some(folder.path().to_owned());
    app.change_settings(|own| own.voice.countdown_seconds = 0);
    let microphone = app.fake_microphone.clone();
    bench.window.press(Modifiers::NONE, Key::R);
    microphone.state().phase = media_engine::recording::RecordingPhase::Recording;
    until(
        &mut bench.window,
        "речи дальше отрезка",
        |window| window.app().state.player.playhead() > seconds(4.0),
    );
    let app = bench.window.app();
    assert!(
        app.voice.as_ref().is_some_and(|voice| voice.is_speaking()),
        "запись оборвали"
    );
    assert_eq!(device.state().phase, PlaybackPhase::Playing);
    bench.window.press(Modifiers::NONE, Key::R);
    let failed = media_engine::error::EngineError::Microphone("gone".into());
    microphone.state().phase = media_engine::recording::RecordingPhase::Failed(failed);
    until(&mut bench.window, "конца записи", |window| {
        window.app().voice.is_none()
    });
    bench.window.settle();
    assert_ne!(
        device.state().phase,
        PlaybackPhase::Playing,
        "включился сам"
    );
    assert!(checked(&mut bench.window).is_some(), "отрезок забыт");
}
