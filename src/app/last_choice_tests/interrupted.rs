//! Выбор, который прервали: жест отменили, между делом выбрали другое, предложенное легло на клип.
use super::*;
use crate::model::keyframe::TimeShift;
use egui::{Event, accesskit::Role};
use egui_kittest::kittest::NodeT as _;

/// У двух клипов по своей коррекции, а в инспекторе открыта предложенная общая. Delete о ней: пока её нет, личные целы, а когда она
/// легла от ручки, уходит со всех выделенных только она.
#[test]
fn delete_takes_the_correction_the_inspector_shows() {
    let (mut window, clips) = with_two_clips();
    for clip in clips {
        run(
            &mut window,
            EditorCommand::AddClipEffect {
                clip,
                kind: EffectKind::from(BuiltInEffect::Correction),
                placement: EffectPlacement::First,
            },
        );
    }
    window.app().state.set_selection(&clips, false);
    window.settle();
    window.open_inspector_tab("Color");
    let stacks = |window: &mut Window| {
        clips.map(|clip| {
            let known = window.app().document().clip(clip).unwrap();
            let effects = known.effects().instances().iter();
            effects.map(|effect| effect.id()).collect::<Vec<_>>()
        })
    };
    let personal = stacks(&mut window);
    let choose = |window: &mut Window| {
        let rows = window.harness.get_all_by_label("Color correction");
        let rows = rows.filter(|row| row.accesskit_node().role() == Role::RadioButton);
        let top = rows.min_by(|one, other| one.rect().top().total_cmp(&other.rect().top()));
        top.expect("общей коррекции не предложили").click();
        window.settle();
        let last = window.app().state.last_choice();
        assert!(matches!(last, LastChoice::Effect { .. }), "{last:?}");
    };
    choose(&mut window);
    window.press(NONE, Key::Delete);
    assert_eq!(stacks(&mut window), personal, "стёрта личная");
    assert!(!notice(&mut window).is_empty());

    choose(&mut window);
    let kind = EffectKind::from(BuiltInEffect::Correction);
    let clips_together = clips.to_vec();
    run(
        &mut window,
        EditorCommand::AddSharedEffect {
            clips: clips_together,
            kind,
        },
    );
    assert_ne!(stacks(&mut window), personal);
    window.press(NONE, Key::Delete);
    assert_eq!(stacks(&mut window), personal, "ушла не общая");
}

/// Выбрали ключ, потом карточку, а чужая программа тем временем сдвинула ключи. На прежнем месте стоит сосед, и щелчок с Shift начинает
/// выбор заново, а не продолжает с соседа.
#[test]
fn shift_after_a_break_starts_a_new_choice() {
    let (mut window, clip) = with_a_pin_and_a_key();
    let set = |at: f64, value: f32| EditorCommand::SetClipKeyframe {
        clip,
        parameter: OPACITY,
        at: seconds(at),
        value: value.into(),
    };
    for (at, value) in [(2.0, 50.0), (3.0, 60.0)] {
        run(&mut window, set(at, value));
    }
    let key = lowest(&window, KEY);
    window.click_at(key, PRIMARY, NONE);
    let source = window.app().document().media_sources()[0].id();
    window.app().state.choose_card(CardKey::Source(source));
    window.settle();
    // Первого ключа не стало, а второй и третий встали на места первого и второго.
    for command in [
        EditorCommand::DeleteClipKeyframe {
            clip,
            parameter: OPACITY,
            at: seconds(1.0),
        },
        EditorCommand::MoveClipKeyframes {
            clip,
            keys: [2.0, 3.0].map(|at| (OPACITY, seconds(at))).to_vec(),
            by: TimeShift::between(seconds(2.0), seconds(1.0)),
        },
    ] {
        window.app().controller.apply(command).unwrap();
    }
    window.settle();
    assert_eq!(keys(&mut window, clip), 2);
    let last = lowest(&window, "Keyframe: Opacity at 2.00 s");
    window.click_at(last, PRIMARY, Modifiers::SHIFT);
    window.settle();
    window.press(NONE, Key::Delete);
    assert_eq!(keys(&mut window, clip), 1, "вместе с ключом ушёл сосед");
    let known = window.app().document().clip(clip).unwrap();
    let track = known.keyframe_track(OPACITY).unwrap();
    assert!(track.key_at(seconds(1.0)).is_some(), "стёрт сосед");
}

/// Потянули ключ и передумали. Взялись за невыбранный — жест выбрал его, и с отменой жеста выбор кончился. Взялись за один из выбранных
/// раньше — выбраны по-прежнему все.
#[test]
fn escape_returns_the_keys_to_the_choice_before_the_drag() {
    for picks_first in [false, true] {
        let (mut window, clip) = with_a_pin_and_a_key();
        run(
            &mut window,
            EditorCommand::SetClipKeyframe {
                clip,
                parameter: OPACITY,
                at: seconds(2.0),
                value: 50.0.into(),
            },
        );
        let first = lowest(&window, KEY);
        let second = lowest(&window, "Keyframe: Opacity at 2.00 s");
        if picks_first {
            window.click_at(second, PRIMARY, NONE);
            window.click_at(first, PRIMARY, Modifiers::SHIFT);
        }
        let button = |pressed| Event::PointerButton {
            pos: first,
            button: PRIMARY,
            pressed,
            modifiers: NONE,
        };
        let aside = Event::PointerMoved(first + Vec2::new(-30.0, 0.0));
        for event in [Event::PointerMoved(first), button(true), aside] {
            window.harness.event(event);
            window.harness.step();
        }
        assert!(window.app().controller.gesture_active(), "ключ не взяли");
        window.press(NONE, Key::Escape);
        window.harness.event(button(false));
        window.settle();
        let chosen = window.app().state.timeline.keys.selected().len();
        assert_eq!(chosen, if picks_first { 2 } else { 0 });
        window.press(NONE, Key::Delete);
        assert!(is_there(&mut window, clip));
        assert_eq!(keys(&mut window, clip), 2 - chosen);
    }
}
