//! Кнопка сброса в живом окне: есть у каждой ручки, видна только у сдвинутой, возвращает исходное
//! значение одним шагом отмены.
use super::{
    editing_tests::Window,
    shape_knob_tests::{value, window_with},
};
use crate::{
    editor::EditorCommand,
    model::{
        clip_style::ClipStyle,
        creative::EffectKind,
        effects::EffectTarget,
        ids::ClipId,
        keyframe::KeyframeParameter,
        mask::{MaskParameter, MaskShape},
        project::MaskEdit,
        time::Time,
    },
    test_support::knob,
};
use effect_catalog::{Effect, built_in};
use egui::{Key, Modifiers, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable as _;
use property::{Gradient, Knob, KnobKind, KnobValue};
use std::sync::Arc;

/// Высоты хватает, чтобы ни одна строка не ушла под прокрутку.
const TALL: egui::Vec2 = vec2(1600.0, 2200.0);

fn is_shown(window: &Window, label: &str) -> bool {
    window.harness.query_all_by_label(label).next().is_some()
}

/// Ставит ручке значение: откуда оно взялось, сбросу всё равно.
fn put(window: &mut Window, clip: ClipId, knob: &Knob, value: &KnobValue) {
    let document = window.harness.state().controller.document();
    let instance = &document.clip(clip).unwrap().effects().instances()[0];
    let command = EditorCommand::SetClipEffectKind {
        clip,
        effect: instance.id(),
        kind: instance.kind().with_value(knob.id(), value).unwrap(),
    };
    window.app().controller.apply(command).unwrap();
    window.settle();
}

/// Значение, непохожее на заводское.
fn another(knob: &Knob) -> KnobValue {
    match (knob.kind(), knob.default()) {
        (KnobKind::Number(number), KnobValue::Number(usual)) => {
            let range = number.slider();
            KnobValue::Number(if usual == range.most {
                range.least
            } else {
                range.most
            })
        }
        (KnobKind::Choice(choice), KnobValue::Choice(usual)) => {
            let mut options = choice.options().iter();
            KnobValue::Choice(options.find(|option| option.id != usual).unwrap().id)
        }
        (_, KnobValue::Flag(on)) => KnobValue::Flag(!on),
        (_, KnobValue::Color([red, green, blue, alpha])) => {
            KnobValue::Color([1.0 - red, 1.0 - green, 1.0 - blue, alpha])
        }
        (_, KnobValue::Curve(curve)) => {
            let points = curve.points().iter().map(|[x, y]| [*x, y * 0.5 + 0.1]);
            KnobValue::Curve(curve.with_points(points.collect()).unwrap())
        }
        (_, KnobValue::Gradient(gradient)) => {
            let mut stops = gradient.stops().to_vec();
            stops[0].color = [0.2, 0.7, 0.4, 1.0];
            KnobValue::Gradient(Gradient::new(stops).unwrap())
        }
        (_, KnobValue::Grid(grid)) => KnobValue::Grid(grid.with_shift(0, [0.05, 0.05]).unwrap()),
        (_, usual) => {
            let parts: Vec<_> = usual.vector().unwrap().iter().map(|it| it + 0.1).collect();
            usual.with_vector(&parts).unwrap()
        }
    }
}

/// Открывает вкладку, сегмент или кружок; у графика имя то же, но он выше.
fn choose(window: &mut Window, label: &str) {
    let found = window
        .harness
        .query_all_by_role_and_label(Role::Button, label);
    let smallest = found.min_by(|a, b| a.rect().height().total_cmp(&b.rect().height()));
    if let Some(button) = smallest {
        button.click();
        window.settle();
    }
}

fn check_every_knob(effect: &Effect) {
    let (mut window, clip) = window_with(effect.id().as_str());
    window.harness.set_size(TALL);
    window.settle();
    for knob in effect.knobs() {
        let name = format!("{}: {}", effect.name(), knob.name());
        put(&mut window, clip, knob, &another(knob));
        // Ручка могла прижать значение к своим пределам.
        let other = value(&window, clip, knob.id().as_str());
        assert_ne!(other, knob.default(), "{name}");
        // Ручка, которая при таких настройках ни на что не влияет, не показана: сбрасывать нечего.
        let document = window.harness.state().controller.document();
        let instance = &document.clip(clip).unwrap().effects().instances()[0];
        let shown = instance.kind().shown_knobs();
        let is_used = shown.iter().any(|it| it.id() == knob.id());
        if is_used {
            if let Some(page) = knob.page() {
                choose(&mut window, page);
            }
            if matches!(knob.kind(), KnobKind::Curve(_) | KnobKind::Range(_)) {
                choose(&mut window, knob.name());
            }
            let label = format!("Reset {}", knob.name());
            // Редкие ручки лежат в свёрнутой группе.
            if let Some(group) = knob.group().filter(|_| !is_shown(&window, &label)) {
                window.click(group);
            }
            assert!(is_shown(&window, &label), "нет сброса: {name}");
            window.click(&label);
            let back = value(&window, clip, knob.id().as_str());
            assert_eq!(back, knob.default(), "{name}");
            assert!(!is_shown(&window, &label), "лишний сброс: {name}");
            window.press(Modifiers::CTRL, Key::Z);
            let undone = value(&window, clip, knob.id().as_str());
            assert_eq!(undone, other, "одна отмена: {name}");
        }
        put(&mut window, clip, knob, &knob.default());
    }
}

#[test]
fn every_knob_of_the_correction_has_a_reset() {
    check_every_knob(built_in::effect(knob("correction")).unwrap());
}

#[test]
fn every_knob_of_the_other_effects_has_a_reset() {
    // Ручки звуковых эффектов рисуют те же строки, а лечь на картинку такой эффект не может.
    let is_picture =
        |effect: &&Arc<Effect>| EffectKind::from(*effect).target() == Some(EffectTarget::Picture);
    let mut checked = 0;
    for effect in built_in::effects().iter().filter(is_picture) {
        if effect.id() != knob("correction") && !effect.knobs().is_empty() {
            check_every_knob(effect);
            checked += 1;
        }
    }
    assert!(checked > 5, "{checked}");
}

/// Ползунок не ездит под мышью, когда рядом появляется кнопка.
#[test]
fn the_button_does_not_move_the_row() {
    let (mut window, clip) = window_with("correction");
    let slider = |window: &Window| {
        let node = window.harness.get_by_role_and_label(Role::Slider, "Tint");
        node.rect()
    };
    let before = slider(&window);
    let effect = built_in::effect(knob("correction")).unwrap();
    let tint = effect.knobs().iter().find(|it| it.name() == "Tint");
    put(&mut window, clip, tint.unwrap(), &KnobValue::Number(20.0));
    assert_eq!(slider(&window), before);
    let reset = window.harness.get_by_label("Reset Tint").rect();
    assert!(reset.left() > before.right() && reset.top() < before.bottom());
}

/// С ключами сброс ставит исходное число под курсором, остальная анимация цела.
#[test]
fn an_animated_knob_is_reset_only_under_the_playhead() {
    let (mut window, clip) = window_with("correction");
    let (effect, start) = {
        let document = window.harness.state().controller.document();
        let clip = document.clip(clip).unwrap();
        (clip.effects().instances()[0].id(), clip.start())
    };
    let parameter = KeyframeParameter::Effect {
        effect,
        key: knob("tint"),
    };
    let later = Time::try_from_secs_f64(1.0).unwrap();
    for (at, tint) in [(Time::ZERO, 40.0), (later, 60.0)] {
        let command = EditorCommand::SetClipKeyframe {
            clip,
            parameter,
            at,
            value: KnobValue::Number(tint),
        };
        window.app().controller.apply(command).unwrap();
    }
    window.seek(start.as_secs_f64());
    window.click("Reset Tint");
    let shown = |window: &Window, at| {
        let clip = window.harness.state().document().clip(clip).unwrap();
        clip.parameter_at(parameter, at).unwrap().number().unwrap()
    };
    assert_eq!(shown(&window, start), 0.0);
    let next = start.checked_add(later).unwrap();
    assert_eq!(shown(&window, next), 60.0);
}

#[test]
fn properties_of_the_clip_are_reset_one_by_one() {
    let mut window = Window::new();
    window.harness.set_size(TALL);
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    let style = ClipStyle {
        pos_x: 120.0,
        rotation: 30.0,
        opacity: 40.0,
        ..ClipStyle::default()
    };
    let moved = EditorCommand::SetClipStyle { clip, style };
    window.app().controller.apply(moved).unwrap();
    window.settle();
    window.open_inspector_tab("Video");
    let look = |window: &Window| {
        let clip = window.harness.state().document().clip(clip).unwrap();
        clip.style().clone()
    };
    window.click("Reset Position");
    let after = look(&window);
    assert_eq!((after.pos_x, after.rotation), (0.0, 30.0), "только своё");
    window.click("Reset Rotation");
    window.click("Reset Opacity");
    assert_eq!(look(&window), ClipStyle::default());
    for label in ["Reset Position", "Reset Rotation", "Reset Opacity"] {
        assert!(!is_shown(&window, label), "{label}");
    }
}

/// Ручки маски возвращаются к нетронутой маске. Цвет выбрал человек: к чему его возвращать, неясно.
#[test]
fn mask_knobs_return_to_an_untouched_mask() {
    let mut window = Window::new();
    window.harness.set_size(TALL);
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    window.click("Add mask");
    window.click("Rectangle");
    assert!(!is_shown(&window, "Reset Feather") && !is_shown(&window, "Reset Width"));
    let shown = |window: &Window| {
        let clip = window.harness.state().document().clip(clip).unwrap();
        let (_, mask) = clip.all_masks().next().unwrap();
        (
            mask.id(),
            [MaskParameter::Feather, MaskParameter::Width].map(|it| mask.values().get(it)),
        )
    };
    let (mask, before) = shown(&window);
    for parameter in [MaskParameter::Feather, MaskParameter::Width] {
        let edit = MaskEdit::Values {
            mask,
            values: vec![(parameter, 77.0)],
        };
        let command = EditorCommand::EditClipMask { clip, edit };
        window.app().controller.apply(command).unwrap();
    }
    window.settle();
    window.click("Reset Feather");
    window.click("Reset Width");
    assert_eq!(shown(&window).1, before);
    let frame = (1920.0, 1080.0);
    assert_eq!(
        MaskShape::Color.usual_value(MaskParameter::Hue, frame),
        None
    );
    let strength = MaskShape::Color.usual_value(MaskParameter::Opacity, frame);
    assert_eq!(strength, Some(100.0));
}
