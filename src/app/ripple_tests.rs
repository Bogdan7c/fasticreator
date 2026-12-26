//! Рябь глазами того, кто монтирует: карточка эффекта и точка капели на картинке, у клипа и у слоя эффектов.
use super::{
    editing_tests::Window,
    object_desk::tests::{press, wait},
};
use crate::{
    editor::EditorCommand,
    library::CreativeEntry,
    model::{
        creative::{EffectKind, EffectPlacement},
        ids::ClipId,
        media::MediaKind,
        shape::ShapeKind,
        time::Time,
    },
};
use effect_catalog::{Settings, built_in};
use egui::{Event, Modifiers, Vec2};
use egui_kittest::kittest::Queryable as _;
use property::{Id, KnobValue};
use std::sync::Arc;

fn dripping() -> EffectKind {
    let id = |name: &str| Id::new(name).unwrap();
    let effect = built_in::effect(id("ripples")).unwrap();
    let kind = EffectKind::Catalog(Settings::new(Arc::clone(effect)));
    kind.with_value(id("falls"), &KnobValue::Choice(id("drip")))
        .unwrap()
}

fn place(window: &Window, clip: ClipId) -> [f32; 2] {
    let clip = window.harness.state().document().clip(clip).unwrap();
    let own = clip.effects().instances()[0].ripples().unwrap();
    own.place(Time::ZERO)
}

fn drag(window: &mut Window, by: Vec2) {
    let handle = window.harness.get_by_label("Where the drops fall");
    let at = handle.rect().center();
    window.harness.event(Event::PointerMoved(at));
    window.harness.step();
    press(window, at, true, Modifiers::NONE);
    for share in [0.25, 0.5, 0.75, 1.0] {
        window.harness.event(Event::PointerMoved(at + by * share));
        window.harness.step();
    }
    press(window, at + by, false, Modifiers::NONE);
    wait(window);
}

/// Точку, куда падают капли, ведут прямо по картинке, и вся поездка отменяется одним шагом.
#[test]
fn the_drip_is_led_by_hand_on_a_clip_and_on_a_layer() {
    for on_layer in [false, true] {
        let mut window = Window::new();
        window.harness.set_size(Vec2::new(1700.0, 1400.0));
        let entry = CreativeEntry::Shape(ShapeKind::Star);
        window.app().create_text(entry, Time::ZERO);
        window.settle();
        let star = window.app().state.selection().clips()[0];
        let command = if on_layer {
            let range = window
                .harness
                .state()
                .document()
                .clip(star)
                .unwrap()
                .timeline();
            EditorCommand::AddEffectLayer {
                effect: dripping(),
                range,
                place: window
                    .app()
                    .document()
                    .layer_place(MediaKind::Video, range, None)
                    .unwrap(),
            }
        } else {
            EditorCommand::AddClipEffect {
                clip: star,
                kind: dripping(),
                placement: EffectPlacement::Last,
            }
        };
        window.app().apply_command(command);
        wait(&mut window);
        let owner = window.app().state.selection().clips()[0];
        assert_eq!(place(&window, owner), [0.0; 2], "слой: {on_layer}");
        drag(&mut window, Vec2::new(60.0, -30.0));
        let [x, y] = place(&window, owner);
        assert!(x > 20.0 && y < -10.0, "слой: {on_layer}: {x} {y}");
        window.press(Modifiers::CTRL, egui::Key::Z);
        window.settle();
        assert_eq!(place(&window, owner), [0.0; 2], "слой: {on_layer}");
    }
}
