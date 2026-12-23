//! Общая правка в живом окне: выделить клипы, покрутить один раз, увидеть на всех.
use super::editing_tests::{PRIMARY, Window};
use crate::{
    editor::EditorCommand,
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        ids::ClipId,
    },
    test_support::knob,
};
use egui::{Key, Modifiers, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable as _;

/// Клип разрезан на три: получаются три клипа одного файла.
fn three_clips() -> (Window, [ClipId; 3]) {
    let mut window = Window::new();
    window.harness.set_size(vec2(1360.0, 1100.0));
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    for at in [1.0, 2.0] {
        window.seek(at);
        window.press(Modifiers::CTRL, Key::B);
    }
    let clips = [0, 1, 2].map(|index| window.video(index));
    (window, clips)
}

fn select(window: &mut Window, clips: &[ClipId]) {
    window.app().state.set_selection(clips, false);
    window.settle();
    window.open_inspector_tab("Color");
}

/// Экспозиция каждой коррекции клипа.
fn exposures(window: &Window, clip: ClipId) -> Vec<f32> {
    let document = window.harness.state().document();
    let effects = document.clip(clip).unwrap().effects().instances().iter();
    let value = |kind: &EffectKind| kind.settings()?.value(knob("exposure"))?.number();
    effects.filter_map(|it| value(it.kind())).collect()
}

/// Тянет ручку Exposure вправо.
fn brighten(window: &mut Window) {
    let slider = window
        .harness
        .get_by_role_and_label(Role::Slider, "Exposure");
    let slider = slider.rect();
    let at = slider.center() + vec2(slider.width() * 0.2, 0.0);
    window.click_at(at, PRIMARY, Modifiers::NONE);
    window.settle();
}

fn choose_scope(window: &mut Window, choice: &str) {
    let combo = window.harness.get_all_by_role(Role::ComboBox);
    // Первый список на вкладке — профиль цвета, второй — «Applies to».
    let combo = combo.max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    let at = combo.unwrap().rect().center();
    window.click_at(at, PRIMARY, Modifiers::NONE);
    window.settle();
    window.click(choice);
    window.settle();
}

#[test]
fn one_knob_corrects_all_the_selected_clips() {
    let (mut window, [a, b, c]) = three_clips();
    select(&mut window, &[a, b]);
    brighten(&mut window);
    let value = exposures(&window, a);
    assert!(value.len() == 1 && value[0] > 0.0);
    assert_eq!(exposures(&window, b), value);
    assert_eq!(exposures(&window, c).len(), 0);
    // Дальше правят любой из них, и отмена одна на всех.
    select(&mut window, &[b]);
    choose_scope(&mut window, "This clip");
    select(&mut window, &[a]);
    window.press(Modifiers::CTRL, Key::Z);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(exposures(&window, a).len() + exposures(&window, b).len(), 0);
}

#[test]
fn a_correction_grows_to_the_whole_file_and_shrinks_back() {
    let (mut window, [a, b, c]) = three_clips();
    select(&mut window, &[a]);
    brighten(&mut window);
    let value = exposures(&window, a);
    choose_scope(&mut window, "All clips of this file");
    for clip in [b, c] {
        assert_eq!(exposures(&window, clip), value);
    }
    select(&mut window, &[c]);
    choose_scope(&mut window, "This clip");
    select(&mut window, &[b]);
    window.click("Remove effect");
    assert_eq!(exposures(&window, b).len(), 0);
    assert_eq!(exposures(&window, a), value);
    assert_eq!(exposures(&window, c), value);
}

/// Правка только у первого клипа: щелчок по её строке раздаёт её остальным выделенным.
#[test]
fn a_lonely_correction_is_shared_with_the_selection() {
    let (mut window, [a, b, c]) = three_clips();
    let vignette = EditorCommand::AddClipEffect {
        clip: a,
        kind: EffectKind::from(BuiltInEffect::Vignette),
        placement: EffectPlacement::Last,
    };
    window.app().controller.apply(vignette).unwrap();
    select(&mut window, &[a, b, c]);
    window.click("Apply Vignette to all");
    let count = |window: &Window| {
        let document = window.harness.state().document();
        let count = |clip| document.clip(clip).unwrap().effects().instances().len();
        [a, b, c].map(count)
    };
    assert_eq!(count(&window), [1, 1, 1]);
    // Удаление при выделенных клипах убирает правку у каждого из них.
    let row = window
        .harness
        .get_by_role_and_label(Role::RadioButton, "Vignette");
    let at = row.rect().center();
    window.click_at(at, PRIMARY, Modifiers::NONE);
    window.click("Remove effect");
    assert_eq!(count(&window), [0, 0, 0]);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(count(&window), [1, 1, 1], "одна отмена на всех");
}
