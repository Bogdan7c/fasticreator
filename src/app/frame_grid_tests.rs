//! Правки ложатся на кадры, а пара «картинка и звук» выделяется и меняется целиком.

use super::editing_tests::{PRIMARY, Window, seconds};
use crate::config::AppConfig;
use crate::editor::{DocumentOrigin, EditorAction, EditorCommand};
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::{
    ClipOpError, ClipSpec, GapPolicy, LinkPolicy, MediaPlace, NewTrackPlace, Project, Speed,
    TrackKind,
};
use crate::model::time::{Time, TimeRange};
use crate::project_file::{AtomicProjectWriter, load_document, save_document};
use crate::test_support::DirectEdits;
use crate::test_support::TempDir;
use egui::{Key, Modifiers, Pos2, Vec2};

fn frame() -> Time {
    Project::new(Default::default())
        .settings()
        .frame_rate()
        .frame_duration()
}

fn on_grid(at: Time) -> bool {
    at.ticks() % frame().ticks() == 0
}

fn drag(window: &mut Window, path: &[Pos2]) {
    window.harness.event(egui::Event::PointerMoved(path[0]));
    window.harness.step();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(button(path[0], true));
    window.harness.step();
    for at in &path[1..] {
        for part in [0.5, 1.0] {
            window
                .harness
                .event(egui::Event::PointerMoved(path[0].lerp(*at, part)));
            window.harness.step();
        }
    }
    window.harness.event(button(path[path.len() - 1], false));
    window.settle();
}

/// Пауза застала курсор посреди кадра: разрез встаёт в начало этого кадра.
#[test]
fn a_cut_lands_on_the_frame_that_is_on_screen() {
    let mut window = Window::new();
    window
        .app()
        .apply_transport_action(crate::state::player::TransportAction::Seek(
            Time::from_ticks(frame().ticks() * 100 + 777),
        ));
    window.settle();
    window.press(Modifiers::CTRL, Key::B);
    let cut = window.clips(TrackKind::Video)[1].start();
    assert_eq!(cut, Time::from_ticks(frame().ticks() * 100));
}

/// Край, утянутый за другой край клипа, оставляет от клипа кадр, а не невидимый обрезок.
#[test]
fn a_clip_trimmed_to_nothing_keeps_one_frame() {
    let mut window = Window::new();
    let end = window.point_at(8.0) - Vec2::new(2.0, 0.0);
    let far_left = window.point_at(0.0) - Vec2::new(300.0, 0.0);
    drag(&mut window, &[end, far_left]);
    assert_eq!(window.clips(TrackKind::Video)[0].duration(), frame());
    assert_eq!(window.clips(TrackKind::Audio)[0].duration(), frame());
}

#[test]
fn a_dragged_edge_stops_on_a_frame() {
    let mut window = Window::new();
    let end = window.point_at(8.0) - Vec2::new(2.0, 0.0);
    for shift in [101.0, 57.3, 13.7] {
        drag(&mut window, &[end, end - Vec2::new(shift, 0.0)]);
        let at = window.clips(TrackKind::Video)[0].end();
        assert!(at < seconds(8.0) && on_grid(at), "край в {at:?}");
        window.press(Modifiers::CTRL, Key::Z);
    }
}

/// Рамка по одной дорожке берёт пару, а клип, с которого рамка сошла, отпускает.
#[test]
fn a_marquee_takes_pairs_and_lets_go_of_what_it_left() {
    let mut window = Window::new();
    window.seek(4.0);
    window.press(Modifiers::CTRL, Key::B);
    window.press(Modifiers::NONE, Key::Escape);
    let sound = window.point_at(1.0) + Vec2::new(0.0, 52.0);
    let below = sound + Vec2::new(0.0, 60.0);
    let far = Pos2::new(window.point_at(7.0).x, sound.y);
    drag(&mut window, &[below, sound]);
    let pair = [
        window.clips(TrackKind::Video)[0].id(),
        window.clips(TrackKind::Audio)[0].id(),
    ];
    let mut chosen = window.app().state.selection().clips().to_vec();
    chosen.sort();
    assert_eq!(chosen, pair);

    drag(&mut window, &[below, far, sound]);
    assert_eq!(window.app().state.selection().clips().len(), 2);

    // Второй Ctrl+щелчок снимает выделение со всей пары.
    let picture = window.point_at(2.0);
    window.click_at(picture, PRIMARY, Modifiers::CTRL);
    assert!(window.app().state.selection().clips().is_empty());
}

/// Клип во весь источник ускорили: проект обязан открыться снова.
#[test]
fn a_project_with_a_retimed_clip_opens_again() {
    for (length, speed) in [(352_800_001, 2.0), (352_800_005, 1.3), (352_800_007, 0.7)] {
        let length = Time::from_ticks(length);
        let mut document = Project::new(Default::default());
        let streams = MediaStreams {
            video: true,
            audio: true,
        };
        let media = document
            .add_source(MediaSourceSpec::new("odd.mp4", streams, length).with_path("/tmp/odd.mp4"))
            .unwrap();
        let range = TimeRange::new(Time::ZERO, length).unwrap();
        let spec = ClipSpec::media("odd.mp4", media, range, Time::ZERO, Speed::NORMAL);
        document
            .insert_media(spec, MediaPlace::NewTrack(NewTrackPlace::Bottom))
            .unwrap();
        let mut app = super::EditorApp::for_tests(AppConfig::default());
        app.replace_document(document, DocumentOrigin::New);
        let clip = app.document().tracks()[0].clips()[0].id();
        app.apply_actions(vec![EditorAction::Command(EditorCommand::SetClipSpeeds {
            paces: vec![crate::model::project::ClipPace {
                clip,
                speed: Speed::from_multiplier(speed).unwrap().into(),
            }],
            gap: GapPolicy::Keep,
            links: LinkPolicy::PreserveLinks,
        })]);
        let changed = app.document().clip(clip).unwrap();
        assert!(changed.source_range().end() <= length, "скорость {speed}");

        let folder = TempDir::new("retimed-clip");
        let path = folder.file("retimed.fcreator");
        save_document(app.document(), &path, &AtomicProjectWriter).unwrap();
        load_document(&path).unwrap_or_else(|error| panic!("скорость {speed}: {error:?}"));
    }
}

/// От клипа в один кадр при ускорении не осталось бы картинки: правка отклоняется.
#[test]
fn a_one_frame_clip_refuses_to_speed_up() {
    let mut window = Window::new();
    let clip = window.video(0);
    let document = window.app().document().clone();
    let mut short = document.clone();
    let end = crate::model::project::ClipEdge::End;
    short.trim_clip(clip, end, frame()).unwrap();
    let double = Speed::from_multiplier(2.0).unwrap();
    assert_eq!(
        short.set_clip_speed(clip, double.into()),
        Err(ClipOpError::TooShortForSpeed)
    );
    assert_eq!(short.clip(clip).unwrap().duration(), frame());
}

/// Звук пары заперт: картинку не увести на новую дорожку, и причина названа верно.
#[test]
fn a_locked_partner_holds_the_whole_pair() {
    let mut window = Window::new();
    let sound = window.app().document().tracks()[1].id();
    let picture = window.app().document().tracks()[0].id();
    for locked in [sound, picture] {
        let lock = |state| {
            EditorAction::Command(EditorCommand::SetTrackState {
                track: locked,
                state: crate::model::project::TrackState::Lock(state),
            })
        };
        window.app().apply_actions(vec![lock(true)]);
        window.settle();
        let body = window.point_at(3.0);
        drag(&mut window, &[body, body + Vec2::new(60.0, -90.0)]);
        drag(&mut window, &[body, body + Vec2::new(60.0, 0.0)]);
        let sound_body = body + Vec2::new(0.0, 52.0);
        drag(
            &mut window,
            &[sound_body, sound_body + Vec2::new(60.0, 90.0)],
        );
        window.assert_pairs(&[(0.0, 8.0)]);
        assert_eq!(window.app().document().tracks().len(), 2);

        let edge = window.point_at(0.0) + Vec2::new(2.0, 0.0);
        drag(&mut window, &[edge, edge - Vec2::new(200.0, 0.0)]);
        window.assert_pairs(&[(0.0, 8.0)]);
        let said = window.app().state.last_notice.clone().unwrap_or_default();
        assert!(said.contains("Unlock"), "причина: {said}");
        window.app().apply_actions(vec![lock(false)]);
        window.settle();
    }
}
