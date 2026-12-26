//! Копии глазами человека: кнопка, ручки, кадр, рамка, ключи и отмена.
use super::{editing_tests::Window, matte_tests::color_at};
use crate::{
    engine::visible_area,
    library::LibraryTab,
    model::{
        copies::{Copies, CopiesKnob},
        ids::ClipId,
        keyframe::KeyframeParameter,
        mask::MaskVector,
        project::Clip,
        shape::ShapeKind,
        time::Time,
    },
};
use egui::{Key, Modifiers, Vec2};
use egui_kittest::kittest::Queryable as _;

/// Прямоугольник посередине кадра.
fn with_rectangle() -> (Window, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1700.0, 1300.0));
    window.app().state.library.select_tab(LibraryTab::Graphics);
    window.settle();
    window.app().create_shape(ShapeKind::Rectangle);
    window.settle();
    let clip = window.harness.state().state.selection().clips()[0];
    (window, clip)
}

fn clip(window: &Window, clip: ClipId) -> &Clip {
    window.harness.state().document().clip(clip).unwrap()
}

fn copies(window: &Window, id: ClipId) -> &Copies {
    clip(window, id).copies().unwrap()
}

fn number(window: &Window, id: ClipId, knob: CopiesKnob) -> f32 {
    copies(window, id).number_at(knob, Time::ZERO)
}

fn width(window: &Window, id: ClipId) -> f32 {
    let document = window.harness.state().document();
    let area = visible_area(document, clip(window, id), Time::ZERO).unwrap();
    area.size.x
}

fn press(window: &mut Window, label: &str) {
    window.harness.get_by_label(label).click();
    window.settle();
}

/// Одна кнопка — и в кадре стена, а на таймлайне прежний клип. Рамка обнимает всю стену. Отмена убирает
/// копии одним шагом.
#[test]
fn one_button_repeats_the_clip() {
    let (mut window, id) = with_rectangle();
    let count = |window: &Window| {
        let tracks = window.harness.state().document().tracks().iter();
        tracks.map(|track| track.clips().len()).sum::<usize>()
    };
    let (alone, clips) = (width(&window, id), count(&window));
    press(&mut window, "Add copies");
    assert_eq!(count(&window), clips);
    let columns = number(&window, id, CopiesKnob::Columns);
    assert!(columns > 1.0, "{columns}");
    let step = copies(&window, id).vector_at(CopiesKnob::Spacing, Time::ZERO);
    let expected = step.x * (columns - 1.0) + alone;
    let whole = width(&window, id);
    assert!(
        (whole - expected).abs() < 2.0,
        "{whole} вместо {expected}: {:?}",
        copies(&window, id)
    );

    let frame = window.harness.state().document().settings().frame_size();
    assert!(expected <= frame.width() as f32, "стена поместилась в кадр");
    let outer = MaskVector::new(step.x * (columns - 1.0) / 2.0, 0.0);
    let bare = [0, 0, 0];
    assert_ne!(color_at(&mut window, outer), bare, "крайняя копия видна");

    window.press(Modifiers::CTRL, Key::Z);
    assert!(clip(&window, id).copies().is_none());
    assert_eq!(color_at(&mut window, outer), bare);
    press(&mut window, "Add copies");
    press(&mut window, "Remove copies");
    assert!(clip(&window, id).copies().is_none());
}

/// На первом уровне только расстановка: тонкости лежат в свёрнутых группах и открываются щелчком.
#[test]
fn rare_knobs_wait_in_folded_groups() {
    let (mut window, _) = with_rectangle();
    press(&mut window, "Add copies");
    for group in ["Each copy", "Each next one", "Random"] {
        let label = format!("Show {group} settings");
        assert!(window.harness.query_by_label(&label).is_some(), "{group}");
    }
    press(&mut window, "Show Random settings");
    assert!(
        window
            .harness
            .query_by_label("Hide Random settings")
            .is_some()
    );
}

/// Ромбик у ручки копий ставит ключ, и второй ключ оживляет стену.
#[test]
fn copies_are_animated_by_keys() {
    let (mut window, id) = with_rectangle();
    press(&mut window, "Add copies");
    press(&mut window, "Add Copies: Across keyframe at the playhead");
    let parameter = KeyframeParameter::Copies(CopiesKnob::Columns.id());
    assert!(clip(&window, id).keyframe_track(parameter).is_some());
    let label = clip(&window, id).parameter_label(parameter);
    assert_eq!(label.as_deref(), Some("Copies: Across"));
}

/// Формула с `index` набрана руками, и каждая копия повёрнута по-своему: первая стоит прямо, вторая уже
/// нет. Обычная ручка того же клипа этого слова не понимает.
#[test]
fn a_formula_gives_every_copy_its_own_value() {
    let (mut window, id) = with_rectangle();
    press(&mut window, "Add copies");
    press(&mut window, "Show Each copy settings");
    let diamond = "Add Copies: Turn, each copy keyframe at the playhead";
    window.harness.get_by_label(diamond).click_secondary();
    window.settle();
    press(&mut window, "Formula\u{2026}");
    for letter in "index * 45".chars() {
        window.harness.event(egui::Event::Text(letter.to_string()));
        window.settle();
    }
    let parameter = KeyframeParameter::Copies(CopiesKnob::EachTurn.id());
    let lead = clip(&window, id).lead(parameter).unwrap();
    assert_eq!(lead.formula().unwrap().text(), "index * 45");
    let mut baked = window.harness.state().document().clone();
    assert!(
        baked.bake_clip_lead(id, parameter).is_err(),
        "у копий ключи общие, волну ими не записать"
    );

    let step = copies(&window, id).vector_at(CopiesKnob::Spacing, Time::ZERO);
    let columns = number(&window, id, CopiesKnob::Columns);
    let rows = number(&window, id, CopiesKnob::Rows);
    let middle = |index: f32| {
        MaskVector::new(
            step.x * (index - (columns - 1.0) / 2.0),
            step.y * -(rows - 1.0) / 2.0,
        )
    };
    let area = crate::engine::one_copy_area(
        window.harness.state().document(),
        clip(&window, id),
        Time::ZERO,
    );
    // Почти у самого угла прямой фигуры: у повёрнутой на 45° там уже пусто.
    let corner = area.unwrap().size.times(0.46);
    let bare = [0, 0, 0];
    let mut seen = |index| color_at(&mut window, middle(index).plus(corner));
    assert_ne!(seen(0.0), bare, "первая стоит прямо");
    assert_eq!(seen(1.0), bare, "вторая повёрнута");
}
