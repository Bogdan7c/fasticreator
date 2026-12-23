//! Список правок в живом окне: открыть, назвать, переставить, выключить, добавить ещё одну.
use super::editing_tests::{PRIMARY, Window};
use crate::{
    editor::EditorCommand,
    library::LibraryTab,
    model::{
        creative::{EffectInstance, EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        ids::ClipId,
    },
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable as _;

/// Клип с размытием, виньеткой и коррекцией — в таком порядке.
fn graded() -> (Window, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(vec2(1360.0, 1100.0));
    let clip = window.video(0);
    for effect in [
        BuiltInEffect::GaussianBlur,
        BuiltInEffect::Vignette,
        BuiltInEffect::Correction,
    ] {
        let add = EditorCommand::AddClipEffect {
            clip,
            kind: EffectKind::from(effect),
            placement: EffectPlacement::Last,
        };
        window.app().controller.apply(add).unwrap();
    }
    window.app().state.select_clip(clip);
    window.settle();
    window.open_inspector_tab("Color");
    (window, clip)
}

fn effects(window: &Window, clip: ClipId) -> Vec<EffectInstance> {
    let document = window.harness.state().document();
    document.clip(clip).unwrap().effects().instances().to_vec()
}

fn titles(window: &Window, clip: ClipId) -> Vec<String> {
    let effects = effects(window, clip);
    effects
        .iter()
        .map(|effect| effect.title().to_owned())
        .collect()
}

fn row(window: &Window, name: &str) -> Rect {
    let row = window
        .harness
        .get_by_role_and_label(Role::RadioButton, name);
    row.rect()
}

fn has_slider(window: &Window, name: &str) -> bool {
    let mut sliders = window
        .harness
        .query_all_by_role_and_label(Role::Slider, name);
    sliders.next().is_some()
}

fn double_click(window: &mut Window, at: Pos2) {
    // Кадр в тестах длится четверть секунды, и обычного срока двойному щелчку мало.
    window.harness.ctx.options_mut(|options| {
        options.input_options.max_double_click_delay = 1.5;
    });
    // Прежние щелчки должны успеть забыться: иначе вышел бы тройной.
    window.harness.event(Event::PointerMoved(at));
    window.harness.run_steps(12);
    for pressed in [true, false, true, false] {
        window.harness.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    window.settle();
}

/// Перенести мышью: строка берётся не с первого же пикселя.
fn carry(window: &mut Window, from: Pos2, to: Pos2) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(Event::PointerMoved(from));
    window.harness.event(button(from, true));
    window.settle();
    for at in [from + vec2(0.0, 8.0), to] {
        window.harness.event(Event::PointerMoved(at));
        window.settle();
    }
    window.harness.event(button(to, false));
    window.settle();
}

#[test]
fn only_the_open_correction_shows_its_knobs() {
    let (mut window, clip) = graded();
    // Сначала открыта коррекция: за ней на эту вкладку и приходят.
    assert!(has_slider(&window, "Exposure") && !has_slider(&window, "Radius"));
    let blur = row(&window, "Gaussian blur").center();
    window.click_at(blur, PRIMARY, Modifiers::NONE);
    assert!(has_slider(&window, "Radius") && !has_slider(&window, "Exposure"));

    // У другого клипа свой выбор, а вернувшись, находят прежний.
    window.app().create_title();
    window.settle();
    assert!(has_slider(&window, "Exposure"));
    window.app().state.select_clip(clip);
    window.settle();
    assert!(has_slider(&window, "Radius"));
    // Открытую правку убрали — открывается коррекция.
    window.click("Remove effect");
    assert_eq!(titles(&window, clip), ["Vignette", "Color correction"]);
    assert!(has_slider(&window, "Exposure"));
}

#[test]
fn a_row_is_carried_to_its_new_place_in_one_step() {
    let (mut window, clip) = graded();
    let from = row(&window, "Color correction").center();
    let to = row(&window, "Gaussian blur").center() - vec2(0.0, 8.0);
    carry(&mut window, from, to);
    let moved = ["Color correction", "Gaussian blur", "Vignette"];
    assert_eq!(titles(&window, clip), moved);
    // В самый низ, и на место самой себя.
    let to = row(&window, "Vignette").center() + vec2(0.0, 8.0);
    let from = row(&window, "Color correction").center();
    carry(&mut window, from, to);
    let last = ["Gaussian blur", "Vignette", "Color correction"];
    assert_eq!(titles(&window, clip), last);
    let same = row(&window, "Vignette").center();
    carry(&mut window, same, same + vec2(0.0, 9.0));
    assert_eq!(titles(&window, clip), last);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(titles(&window, clip), moved, "одна отмена на перенос");
}

#[test]
fn a_correction_gets_a_name_of_its_own() {
    let (mut window, clip) = graded();
    let at = row(&window, "Color correction").center();
    let rename = |window: &mut Window, at: Pos2, keys: &str, end: Key| {
        double_click(window, at);
        window.harness.event(Event::Text(keys.into()));
        window.settle();
        window.press(Modifiers::NONE, end);
        window.settle();
    };
    rename(&mut window, at, "Skin", Key::Enter);
    assert_eq!(titles(&window, clip)[2], "Skin");
    let parameter = effects(&window, clip)[2].name().cloned();
    assert_eq!(parameter.unwrap().as_str(), "Skin");
    rename(&mut window, at, "Sky", Key::Escape);
    assert_eq!(titles(&window, clip)[2], "Skin", "Escape ничего не меняет");
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(titles(&window, clip)[2], "Color correction");
}

#[test]
fn the_dot_switches_a_correction_without_opening_it() {
    let (mut window, clip) = graded();
    let label = "Enable Vignette";
    let find = |window: &Window| {
        let role = Role::CheckBox;
        let dot = window.harness.get_by_role_and_label(role, label);
        dot.rect().center()
    };
    let dot = find(&window);
    window.click_at(dot, PRIMARY, Modifiers::NONE);
    assert!(!effects(&window, clip)[1].enabled());
    assert!(has_slider(&window, "Exposure"), "открыта прежняя правка");
    window.click_at(dot, PRIMARY, Modifiers::NONE);
    assert!(effects(&window, clip)[1].enabled());
}

#[test]
fn the_buttons_add_a_second_correction_or_lead_to_the_effects() {
    let (mut window, clip) = graded();
    let blur = row(&window, "Gaussian blur").center();
    window.click_at(blur, PRIMARY, Modifiers::NONE);
    window.click("Correction");
    // Новая встала сразу за открытой и открылась сама.
    let expected = [
        "Gaussian blur",
        "Color correction",
        "Vignette",
        "Color correction",
    ];
    assert_eq!(titles(&window, clip), expected);
    assert!(has_slider(&window, "Exposure"));
    window.app().state.library.select_tab(LibraryTab::Media);
    window.settle();
    window.click("Effect");
    assert_eq!(window.app().state.library.tab, LibraryTab::Effects);
}
