//! Стабилизация в настоящем окне: включить, покрутить, подержать предмет, увидеть ответ.
use super::super::{
    editing_tests::{Window, seconds},
    tracking_desk::tests::{FRAMES, answer, draw_box, objects, opened, sightings},
};
use crate::{
    editor::{Basis, CommandError, EditorCommand, apply_to},
    engine::{
        object_tracking::fake::TrackingProgress,
        steady_making::{PrintedAsk, SteadyAsk, fake::SteadyProgress},
    },
    model::{
        ids::ClipId,
        knowledge::Question,
        project::{Follower, Place, TrackingEdit},
        steadiness::{Steadiness, SteadyMode},
        tracking::scene,
    },
    session::services::objects::steady::SteadyState,
};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    error::EngineError,
    steady::{Hold, Steadied, SteadyBy, SteadyNeed},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn steadiness(window: &Window, clip: ClipId) -> Option<Steadiness> {
    let document = window.harness.state().document();
    document.clip(clip).unwrap().steadiness().copied()
}

fn asks(window: &mut Window) -> Vec<SteadyAsk> {
    SteadyAsk::all_of(window.app().document())
}

/// О чём просит документ, когда служба об этом уже узнала.
pub(in crate::app) fn wanted(window: &mut Window) -> Vec<SteadyNeed> {
    let needs = |window: &mut Window| {
        let asks = asks(window).into_iter();
        asks.map(|ask| ask.need).collect::<Vec<_>>()
    };
    let needs = needs(window);
    until("службы, которая взялась", || {
        let state = window.app().fake_steady.state();
        needs.iter().all(|need| state.asked.contains(need))
    });
    needs
}

/// Ждёт службу, не рисуя окна: с каждым кадром у него проходит время, и правки успели бы стихнуть.
fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !is_so() {
        assert!(Instant::now() < deadline, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn ready(zoom: f64, hold_zoom: Option<f64>) -> SteadyProgress {
    SteadyProgress::Ready(Arc::new(Steadied::shifted([0.05, 0.0], zoom, hold_zoom)))
}

/// Служба отвечает на всё, о чём просит документ, и на то, на что уже отвечала.
pub(in crate::app) fn reply(window: &mut Window, progress: SteadyProgress) {
    wanted(window);
    let app = window.app();
    app.fake_steady.state().progress = Some(progress.clone());
    app.engine_ports.objects().steady().begins_anew();
    app.engine_ports.afresh().ask_again();
    let asks: Vec<_> = asks(window).into_iter().map(PrintedAsk::from).collect();
    let app = window.app();
    let host = app.controller.host().clone();
    let steady = app.engine_ports.objects().steady().clone();
    until("ответа службы", || {
        let known = &host.everywhere().documents[0].knowledge;
        asks.iter().all(|ask| {
            let state = steady.state_of(ask, known);
            match (&state, &progress) {
                // Начатое посреди очистки кеша пересмотрят ещё раз: такой ответ не последний.
                (SteadyState::Ready(path), SteadyProgress::Ready(given)) => {
                    Arc::ptr_eq(path, given) && steady.has_settled(ask)
                }
                (SteadyState::Failed(error), SteadyProgress::Failed(given)) => {
                    error == given && steady.has_settled(ask)
                }
                (SteadyState::Working(share), SteadyProgress::Working(given)) => share == given,
                _ => false,
            }
        })
    });
    window.settle();
}

#[test]
fn a_clip_is_steadied_from_the_inspector_and_the_player_gets_the_answer() {
    let (mut window, clip) = opened();
    assert!(wanted(&mut window).is_empty());
    window.click("Smooth");
    let wish = steadiness(&window, clip).expect("включено");
    assert_eq!(wish.mode(), SteadyMode::Smooth);
    let needs = wanted(&mut window);
    assert_eq!(needs.len(), 1);
    let SteadyBy::Camera(filmed) = &needs[0].by else {
        panic!("{needs:?}");
    };
    assert!(filmed.source.ends_with("street.mp4"));
    assert_eq!(needs[0].wish.hold, Hold::Smooth { window: 0.5 });
    assert!((needs[0].wish.most_zoom - 1.15).abs() < 1e-6);
    window.harness.get_by_label("Studying the camera… 0%");

    let steady = |window: &mut Window| {
        let state = window.app().fake_playback().state();
        let clip = &state.timeline.visual_tracks[0].clips[0];
        clip.steady.ready().cloned()
    };
    assert!(steady(&mut window).is_none(), "пока виден снятый кадр");
    reply(&mut window, ready(1.08, None));
    assert!(steady(&mut window).is_some(), "ответ дошёл до плеера сам");
    window
        .harness
        .get_by_label("Zoomed in 8% to hide the edges");

    // Часть клипа тёмная: об этом говорится прямо, а остальное выправлено.
    let dark = Steadied::shifted([0.05, 0.0], 1.08, None).with_unseen(0.222);
    reply(&mut window, SteadyProgress::Ready(Arc::new(dark)));
    let warning = "Nothing to hold on to in 22% of the clip, so the camera is guessed there.";
    window.harness.get_by_label(warning);
    window
        .harness
        .get_by_label("Zoomed in 8% to hide the edges");
    reply(&mut window, ready(1.08, None));
    assert!(window.harness.query_by_label(warning).is_none());

    window.click("Tripod");
    assert_eq!(
        steadiness(&window, clip).unwrap().mode(),
        SteadyMode::Tripod
    );
    assert_eq!(wanted(&mut window)[0].wish.hold, Hold::Tripod);
    // Не хватило приближения: сколько нужно, известно, и поставить его можно одной кнопкой.
    reply(&mut window, ready(1.15, Some(1.431)));
    window
        .harness
        .get_by_label("The camera moves too far to stand still, so it glides.");
    window.click("Zoom in 44% to hold");
    assert_eq!(steadiness(&window, clip).unwrap().most_zoom(), 44.0);
    window.press(Modifiers::CTRL, Key::Z);
    reply(&mut window, ready(1.15, Some(2.0)));
    window.harness.get_by_label(
        "The camera moves too far to stand still, so it glides. Trim the clip or choose Smooth.",
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(
        steadiness(&window, clip).unwrap().mode(),
        SteadyMode::Smooth
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert!(steadiness(&window, clip).is_none());
    assert!(steady(&mut window).is_none(), "отмена вернула снятый кадр");
    assert!(wanted(&mut window).is_empty());

    window.click("Smooth");
    let failure = SteadyProgress::Failed(EngineError::NothingToTrack);
    reply(&mut window, failure);
    window
        .harness
        .get_by_label("There is nothing to hold on to in this clip.");
    window.click("Off");
    assert!(steadiness(&window, clip).is_none());
}

/// Просьбу выделенного клипа собирают один раз на версию документа: у предмета с долгим путём это тысячи точек, а окно спрашивает о ней в каждом кадре, и не один раз.
#[test]
fn the_ask_of_the_selected_clip_is_gathered_once_per_edit() {
    let (mut window, _) = opened();
    window.click("Smooth");
    reply(&mut window, ready(1.0, None));
    let ask = |window: &mut Window| {
        window
            .app()
            .selected_steady()
            .expect("стабилизация включена")
    };
    let smooth = ask(&mut window);
    window.settle();
    assert!(ask(&mut window).is_the_same(&smooth), "документ прежний");
    window.click("Tripod");
    let tripod = ask(&mut window);
    assert!(!tripod.is_the_same(&smooth));
    assert_eq!(tripod.need().wish.hold, Hold::Tripod);
    window.click("Off");
    assert!(window.app().selected_steady().is_none());
}

#[test]
fn an_object_is_drawn_and_held_in_one_go() {
    let (mut window, clip) = opened();
    window.click("Object");
    assert!(steadiness(&window, clip).is_none(), "держать ещё нечего");
    draw_box(&mut window);
    window.settle();
    let found = TrackingProgress {
        sightings: sightings(FRAMES),
        share: 1.0,
        outcome: Some(Ok(())),
    };
    answer(&mut window, found);
    let object = objects(&window)[0].0;
    let wish = steadiness(&window, clip).expect("кадр держит предмет");
    assert_eq!(wish.mode(), SteadyMode::Object(object));
    let needs = wanted(&mut window);
    let SteadyBy::Object { frames, .. } = &needs[0].by else {
        panic!("{needs:?}");
    };
    assert_eq!(frames.len(), FRAMES as usize);
    assert!((frames[90].place[0] - 0.03).abs() < 1e-5);

    // Рамка предмета на экране едет вместе с выправленным кадром.
    let middle = |window: &Window| {
        let document = &window.harness.state().controller.known();
        let known = document.tracked_objects().get(object).unwrap();
        let shown = document
            .object_on_clip(clip, known.path(), known.outline(), document.knowledge())
            .unwrap();
        shown.pose_at(seconds(1.0)).place.x
    };
    let before = middle(&window);
    reply(&mut window, ready(1.0, None));
    let width = {
        let document = window.harness.state().document();
        document.settings().frame_size().width() as f32
    };
    let moved = middle(&window) - before;
    assert!((moved - 0.05 * width).abs() < 0.5, "{moved}");
    // Одна отмена убирает и предмет, и стабилизацию.
    window.press(Modifiers::CTRL, Key::Z);
    assert!(steadiness(&window, clip).is_none() && objects(&window).is_empty());
}

/// Пока считается новый путь камеры, на экране стоит прежний. Окну он годится, как и раньше, а тому, кто правку
/// подтверждает, отвечают, чего не хватает.
#[test]
fn an_earlier_path_is_shown_but_never_confirmed() {
    let (mut window, clip) = opened();
    window.click("Smooth");
    reply(&mut window, ready(1.0, None));
    // Попросили другого: на него ещё не ответили.
    window.app().fake_steady.state().progress = Some(SteadyProgress::Working(0.5));
    window.click("Tripod");
    reply(&mut window, SteadyProgress::Working(0.5));
    let is_shown = {
        let state = window.app().fake_playback().state();
        let clip = &state.timeline.visual_tracks[0].clips[0];
        clip.steady.ready().is_some()
    };
    assert!(is_shown, "прежний путь на экране");

    // Титр сажают на предмет этого ролика: место предмета зависит от пути.
    let media = window.app().document().media_sources()[0].id();
    let add = TrackingEdit::Add {
        object: Box::new(scene::object_spec(media)),
        attach: None,
        at: seconds(0.0),
        lay: None,
        when_hidden: Default::default(),
    };
    window.app().apply_command(EditorCommand::EditTracking(add));
    window.settle();
    let object = objects(&window)[0].0;
    let known = window.harness.state().controller.known();
    // Над роликом с самого начала лежит титр.
    let title = known.tracks()[0].clips()[0].id();
    let at = seconds(1.0);
    let follow = known.follow_from_here(Follower::Clip(title), object, at, known.knowledge());
    let command = EditorCommand::EditTracking(TrackingEdit::Follow {
        clip: title,
        follow: Some(follow.expect("по прежнему пути место предмета видно")),
        seen_at: at,
    });
    let mut attempt = known.project().clone();
    let final_basis = Basis::Final(known.knowledge());
    let refused = apply_to(&mut attempt, Place::MAIN, command.clone(), final_basis);
    let order = known.steady_order_of(clip).unwrap();
    let missing = Question::Camera {
        source: order.source,
        span: order.span,
    };
    assert_eq!(refused, Err(CommandError::NotReady(vec![missing])));
    window.app().apply_command(command.clone());
    window.settle();
    let followed = |window: &Window| {
        let document = window.harness.state().document();
        document.clip(title).unwrap().follow().is_some()
    };
    assert!(followed(&window), "окно правит то, что видно");

    window.press(Modifiers::CTRL, Key::Z);
    reply(&mut window, ready(1.0, None));
    let known = window.harness.state().controller.known();
    let mut attempt = known.project().clone();
    apply_to(
        &mut attempt,
        Place::MAIN,
        command,
        Basis::Final(known.knowledge()),
    )
    .unwrap();
}
