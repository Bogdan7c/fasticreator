//! Скорость клипа в настоящем окне: линия на клипе, её меню, плитки и переключатели инспектора.

use super::editing_tests::{PRIMARY, Window};
use super::random_edits_tests::drag;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::keyframe::EasingPreset;
use crate::model::project::{Clip, ClipEdge, ClipMotion, Speed, TrackKind};
use crate::model::speed_curve::{FrameFill, SoundPitch, SpeedCurve, SpeedPreset};
use crate::model::time::Time;
use egui::{Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::kittest::Queryable as _;

const UP: Vec2 = Vec2::new(0.0, -1.0);
const DOWN: Vec2 = Vec2::new(0.0, 1.0);

/// Окно, где на клипе видна линия скорости.
fn window_with_line() -> Window {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1360.0, 1100.0));
    // Как после щелчка по клипу: звук выделен вместе с картинкой.
    let clips = [picture(&window).id(), sound(&window).id()];
    window.app().state.set_selection(&clips, false);
    window.settle();
    window.press(Modifiers::CTRL, Key::T);
    window
}

fn picture(window: &Window) -> &Clip {
    window.clips(TrackKind::Video)[0]
}

fn sound(window: &Window) -> &Clip {
    window.clips(TrackKind::Audio)[0]
}

fn center(window: &Window, label: &str) -> Pos2 {
    window.harness.get_by_label(label).rect().center()
}

fn drag_by(window: &mut Window, label: &str, by: Vec2) {
    let from = center(window, label);
    drag(window, from, &[from + by], Modifiers::NONE);
    window.settle();
}

/// Кривая есть, и у звука она та же: губы не разошлись со словами.
fn assert_together(window: &Window) {
    assert_eq!(picture(window).speed(), sound(window).speed());
    assert_eq!(picture(window).timeline(), sound(window).timeline());
}

/// Щелчок по кнопке инспектора, до которой ещё надо докрутить.
fn click_in_inspector(window: &mut Window, label: &str) {
    window.harness.get_by_label(label).scroll_to_me();
    window.settle();
    window.settle();
    window.click(label);
}

fn speeds(curve: &SpeedCurve) -> Vec<f64> {
    let sections = 0..=curve.points().len();
    let speed = |section| curve.section_speed(section).unwrap().ratio().as_f64();
    sections.map(speed).collect()
}

#[test]
fn the_line_appears_by_key_and_changes_the_speed_of_picture_and_sound() {
    let mut window = Window::new();
    assert!(window.harness.query_by_label("Speed 1x").is_none());
    window.press(Modifiers::CTRL, Key::T);
    // Линия одна на картинку и её звук.
    window.harness.get_by_label("Speed 1x");
    drag_by(&mut window, "Speed 1x", UP * 70.0);
    let fast = picture(&window).speed().first().ratio().as_f64();
    assert!((3.0..3.4).contains(&fast), "{fast}");
    assert_together(&window);
    assert!(picture(&window).duration() < Time::try_from_secs_f64(2.8).unwrap());
    // Вся протяжка — одна отмена.
    window.press(Modifiers::CTRL, Key::Z);
    assert!(picture(&window).speed().is_normal() && sound(&window).speed().is_normal());
    window.assert_pairs(&[(0.0, 8.0)]);

    window.press(Modifiers::CTRL, Key::T);
    assert!(window.harness.query_by_label("Speed 1x").is_none());
}

#[test]
fn a_drag_that_comes_back_or_is_cancelled_changes_nothing() {
    let mut window = window_with_line();
    let before = window.app().document().clone();
    let from = center(&window, "Speed 1x");
    drag(
        &mut window,
        from,
        &[from + DOWN * 60.0, from],
        Modifiers::NONE,
    );
    assert!(*window.app().document() == before);
    window.press(Modifiers::CTRL, Key::Z);
    assert!(*window.app().document() == before);

    // Escape посреди протяжки.
    for event in [
        egui::Event::PointerMoved(from),
        egui::Event::PointerButton {
            pos: from,
            button: PRIMARY,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        egui::Event::PointerMoved(from + DOWN * 40.0),
        egui::Event::PointerMoved(from + DOWN * 60.0),
    ] {
        window.harness.event(event);
        window.harness.step();
    }
    assert!(*window.app().document() != before);
    window.press(Modifiers::NONE, Key::Escape);
    assert!(*window.app().document() == before);
    assert!(window.app().state.timeline.speed_line.drag().is_none());
}

#[test]
fn a_point_at_the_playhead_splits_the_speed_and_its_ramp_is_adjustable() {
    let mut window = window_with_line();
    window.seek(4.0);
    window.press(Modifiers::SHIFT, Key::B);
    assert_eq!(picture(&window).speed().points().len(), 1);
    assert_eq!(picture(&window).speed().points()[0].at.as_secs_f64(), 4.0);
    window.assert_pairs(&[(0.0, 8.0)]);
    // Второй раз на том же месте точка не встаёт.
    window.press(Modifiers::SHIFT, Key::B);
    assert_eq!(picture(&window).speed().points().len(), 1);

    // Правая половина замедляется, левая остаётся.
    let right = window
        .harness
        .get_all_by_label("Speed 1x")
        .map(|node| node.rect().center())
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    drag(&mut window, right, &[right + DOWN * 60.0], Modifiers::NONE);
    window.settle();
    let speeds = speeds(picture(&window).speed());
    assert_eq!(speeds[0], 1.0);
    assert!((0.3..0.45).contains(&speeds[1]), "{speeds:?}");
    assert_together(&window);

    // Ручку тянут от точки — переход длиннее; к точке — рывок.
    let reach = |window: &Window| picture(window).speed().points()[0].ramp;
    let before = reach(&window);
    drag_by(&mut window, "Ramp 1 start", Vec2::new(-60.0, 0.0));
    assert!(reach(&window).before > before.before);
    assert_eq!(reach(&window).after, before.after);
    for (label, inward) in [("Ramp 1 start", 900.0), ("Ramp 1 end", -900.0)] {
        drag_by(&mut window, label, Vec2::new(inward, 0.0));
    }
    assert_eq!(
        (reach(&window).before, reach(&window).after),
        (Time::ZERO, Time::ZERO)
    );

    // Точку тянут вбок: она остаётся под рукой, хотя клип становится длиннее.
    let from = center(&window, "Speed point 1");
    let at = |window: &Window| {
        let clip = picture(window);
        clip.timeline_time_of(clip.speed().points()[0].at)
            .as_secs_f64()
    };
    let (point_before, x_before) = (at(&window), from.x);
    drag_by(&mut window, "Speed point 1", Vec2::new(-80.0, 0.0));
    assert!(at(&window) < point_before - 0.3);
    assert!(center(&window, "Speed point 1").x < x_before);
    assert_together(&window);
}

#[test]
fn double_click_adds_a_point_and_menus_shape_and_remove_it() {
    let mut window = window_with_line();
    window.harness.ctx.options_mut(|options| {
        options.input_options.max_double_click_delay = 2.0;
    });
    let line = center(&window, "Speed 1x");
    let at = line - Vec2::new(150.0, 0.0);
    for _ in 0..2 {
        for pressed in [true, false] {
            window.harness.event(egui::Event::PointerMoved(at));
            window.harness.event(egui::Event::PointerButton {
                pos: at,
                button: PRIMARY,
                pressed,
                modifiers: Modifiers::NONE,
            });
            window.harness.step();
        }
    }
    window.settle();
    assert_eq!(picture(&window).speed().points().len(), 1);
    let shown = center(&window, "Speed point 1");
    assert!((shown.x - at.x).abs() < 3.0, "точка там, где щёлкнули");

    // Готовая скорость участка из меню.
    let first = window
        .harness
        .get_all_by_label("Speed 1x")
        .map(|node| node.rect().center())
        .min_by(|a, b| a.x.total_cmp(&b.x))
        .unwrap();
    window.click_at(first, PointerButton::Secondary, Modifiers::NONE);
    window.click("4x");
    assert_eq!(speeds(picture(&window).speed()), [4.0, 1.0]);
    assert_together(&window);

    let point = center(&window, "Speed point 1");
    window.click_at(point, PRIMARY, Modifiers::NONE);
    window.click("Linear");
    let easing = picture(&window).speed().points()[0].ramp.easing;
    assert_eq!(easing.preset(), Some(EasingPreset::Linear));
    // Форма тянется на графике; вся протяжка — одна отмена.
    drag_by(&mut window, "Curve start handle", Vec2::new(30.0, 10.0));
    assert_eq!(
        picture(&window).speed().points()[0].ramp.easing.preset(),
        None
    );
    assert_together(&window);
    window.click("Delete speed point");
    assert_eq!(
        picture(&window).speed().constant(),
        Speed::from_multiplier(4.0).ok()
    );
    window.press(Modifiers::CTRL, Key::Z);
    window.press(Modifiers::CTRL, Key::Z);
    let easing = picture(&window).speed().points()[0].ramp.easing;
    assert_eq!(easing.preset(), Some(EasingPreset::Linear));
}

#[test]
fn a_backward_clip_is_edited_by_the_same_hand_movements() {
    let mut window = window_with_line();
    window.press(Modifiers::CTRL, Key::R);
    assert_eq!(picture(&window).motion(), ClipMotion::Reverse);
    window.seek(3.0);
    window.press(Modifiers::SHIFT, Key::B);
    let shown = |window: &Window| {
        let clip = picture(window);
        clip.timeline_time_of(clip.speed().points()[0].at)
            .as_secs_f64()
    };
    assert!((shown(&window) - 3.0).abs() < 0.001);
    drag_by(&mut window, "Speed point 1", Vec2::new(60.0, 0.0));
    assert!(shown(&window) > 3.2);
    assert_together(&window);
}

#[test]
fn ready_ramps_put_the_main_moment_under_the_playhead() {
    let mut window = window_with_line();
    window.seek(3.0);
    for preset in SpeedPreset::ALL {
        window.seek(3.0_f64.min(picture(&window).end().as_secs_f64() * 0.4));
        click_in_inspector(&mut window, preset.label());
        assert!(picture(&window).speed().constant().is_none(), "{preset:?}");
        assert_together(&window);
        window.press(Modifiers::CTRL, Key::Z);
        assert!(
            picture(&window).speed().is_normal(),
            "{preset:?} — одна отмена"
        );
    }
    window.seek(3.0);
    click_in_inspector(&mut window, SpeedPreset::SpeedRamp.label());
    let main = Time::try_from_secs_f64(3.0).unwrap();
    assert!((picture(&window).speed().speed_at(main) - 0.4).abs() < 1e-6);
    // Сброс возвращает обычный ход.
    click_in_inspector(&mut window, "Reset speed");
    assert!(picture(&window).speed().is_normal());
    window.assert_pairs(&[(0.0, 8.0)]);
}

#[test]
fn frame_choices_appear_with_an_unusual_speed_and_reach_the_document() {
    let mut window = window_with_line();
    assert!(window.harness.query_by_label("Blend").is_none());
    click_in_inspector(&mut window, SpeedPreset::RampDown.label());
    for (label, frames) in [("Blend", FrameFill::Blend), ("Smooth", FrameFill::Smooth)] {
        click_in_inspector(&mut window, label);
        for clip in [picture(&window), sound(&window)] {
            assert_eq!(clip.speed_rendering().frames, frames);
        }
    }
    let role = egui::accesskit::Role::CheckBox;
    let toggle = |window: &mut Window| {
        let switch = |window: &Window| {
            let switch = window.harness.get_by_role_and_label(role, "Keep pitch");
            switch.scroll_to_me();
            switch.rect()
        };
        switch(window);
        window.settle();
        window.settle();
        let place = switch(window).center();
        window.click_at(place, PRIMARY, Modifiers::NONE);
    };
    toggle(&mut window);
    assert_eq!(
        sound(&window).speed_rendering().pitch,
        SoundPitch::FollowSpeed
    );
    toggle(&mut window);
    assert_eq!(sound(&window).speed_rendering().pitch, SoundPitch::Keep);
}

/// Запертую дорожку линия показывает, но не отдаёт.
#[test]
fn a_locked_track_only_shows_its_line() {
    let mut window = window_with_line();
    window.harness.get_by_label("Speed 1x");
    let track = window.app().document().tracks()[0].id();
    let lock = crate::model::project::TrackState::Lock(true);
    window
        .app()
        .apply_actions(vec![crate::editor::EditorAction::Command(
            crate::editor::EditorCommand::SetTrackState { track, state: lock },
        )]);
    window.settle();
    assert!(window.harness.query_by_label("Speed 1x").is_none());
}

/// Звук кончается позже картинки: линия видна и на нём, иначе до точек на хвосте не добраться.
#[test]
fn sound_longer_than_its_picture_has_its_own_line() {
    let mut window = window_with_line();
    shorten_the_picture(&mut window);
    assert_eq!(window.harness.get_all_by_label("Speed 1x").count(), 2);
    window.seek(7.0);
    window.press(Modifiers::SHIFT, Key::B);
    let at = Time::try_from_secs_f64(7.0).unwrap();
    for clip in [picture(&window), sound(&window)] {
        assert_eq!(clip.speed().points()[0].at, at);
    }
    window.click("Speed point 1");
    window.click("Delete speed point");
    assert!(sound(&window).speed().is_normal() && picture(&window).speed().is_normal());
}

/// Ползунок общей скорости не разводит пару, даже если её половины обрезаны по-разному, и
/// протяжка туда и обратно не копит ошибку.
#[test]
fn the_overall_slider_keeps_the_shape_and_the_pair() {
    let mut window = window_with_line();
    shorten_the_picture(&mut window);
    click_in_inspector(&mut window, SpeedPreset::SpeedRamp.label());
    let before = window.app().document().clone();
    let slider = |window: &mut Window| {
        let role = egui::accesskit::Role::Slider;
        let row = |window: &Window| {
            let node = window.harness.get_by_role_and_label(role, "Clip speed");
            node.scroll_to_me();
            node.rect()
        };
        row(window);
        window.settle();
        window.settle();
        row(window)
    };
    let track = slider(&mut window);
    let (near, far) = (track.center(), track.right_center() - Vec2::X * 4.0);
    drag(&mut window, far, &[near], Modifiers::NONE);
    window.settle();
    let direct = window.app().document().clone();
    assert!(direct != before);
    assert_eq!(picture(&window).speed(), sound(&window).speed());
    assert_eq!(picture(&window).speed().points().len(), 2);

    window.press(Modifiers::CTRL, Key::Z);
    assert!(*window.app().document() == before);
    let track = slider(&mut window);
    let left = track.left_center() + Vec2::X * 4.0;
    drag(&mut window, far, &[left, far, near], Modifiers::NONE);
    window.settle();
    assert!(*window.app().document() == direct);
}

/// Число, набранное руками, к обычной скорости не прилипает.
#[test]
fn a_typed_speed_close_to_normal_is_taken_as_it_is() {
    let mut window = window_with_line();
    window.harness.get_by_label("Clip speed: 1x").scroll_to_me();
    window.settle();
    window.settle();
    let place = center(&window, "Clip speed: 1x");
    window.click_at(place, PRIMARY, Modifiers::NONE);
    window.press(Modifiers::CTRL, Key::A);
    window.harness.event(egui::Event::Text("1.02".to_owned()));
    window.harness.step();
    window.press(Modifiers::NONE, Key::Enter);
    let speed = picture(&window).speed().first().ratio().as_f64();
    assert!((speed - 1.02).abs() < 1e-6, "{speed}");
}

/// Картинка кончается на шестой секунде, звук — на восьмой.
fn shorten_the_picture(window: &mut Window) {
    let command = EditorCommand::TrimClip {
        clip: picture(window).id(),
        edge: ClipEdge::End,
        at: Time::try_from_secs_f64(6.0).unwrap(),
    };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
}
