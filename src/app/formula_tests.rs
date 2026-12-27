//! Формула в живом окне: от правой кнопки на ручке до нарисованного кадра.
use super::{
    creative_tests::cut_video_app,
    editing_tests::{Window, seconds},
    motion_tests::drawn,
};
use crate::model::{
    ids::ClipId,
    keyframe::{KeyframeParameter, StyleParameter},
    lead::{Lead, LeadFormula},
    project::Clip,
};
use crate::test_support::DirectEdits;
use egui::{Event, Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable as _;

const SCALE: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Scale);
const ROTATION: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Rotation);
const PICK: &str = "Use another control";

/// Первый клип растёт от 100 до 200 % за первую секунду, и он же выбран.
struct Scene {
    window: Window,
    clips: Vec<ClipId>,
}

fn scene() -> Scene {
    let (mut app, clips) = cut_video_app();
    let mut project = app.document().clone();
    for (at, value) in [(0.0, 100.0), (1.0, 200.0)] {
        project
            .set_clip_keyframe(clips[0], SCALE, seconds(at), value)
            .unwrap();
    }
    app.replace_document(project, crate::editor::DocumentOrigin::New);
    app.state.select_clip(clips[0]);
    let mut window = Window::new();
    *window.app() = app;
    window.settle();
    Scene { window, clips }
}

impl Scene {
    fn clip(&mut self, index: usize) -> Clip {
        let clip = self.clips[index];
        self.window.app().document().clip(clip).unwrap().clone()
    }

    fn lead(&mut self, index: usize) -> Option<Lead> {
        self.clip(index).lead(ROTATION).cloned()
    }

    fn formula(&mut self, index: usize) -> LeadFormula {
        self.lead(index).unwrap().formula().unwrap().clone()
    }

    fn rotation(&mut self, index: usize, at: f64) -> f32 {
        let value = self.clip(index).parameter_at(ROTATION, seconds(at));
        value.unwrap().number().unwrap()
    }

    fn click(&mut self, label: &str) {
        self.window.harness.get_by_label(label).click();
        self.window.settle();
    }

    fn has(&self, label: &str) -> bool {
        self.window.harness.query_by_label(label).is_some()
    }

    /// Открывает формулу поворота правой кнопкой на ромбике.
    fn open(&mut self) {
        let diamond = "Add Rotation keyframe at the playhead";
        self.window.harness.get_by_label(diamond).click_secondary();
        self.window.settle();
        self.click("Formula\u{2026}");
    }

    /// Печатает по букве, как человек: каждая сама доходит до документа.
    fn type_letters(&mut self, text: &str) {
        for letter in text.chars() {
            self.window.harness.event(Event::Text(letter.to_string()));
            self.window.settle();
        }
    }

    /// Стирает всё и печатает заново.
    fn retype(&mut self, text: &str) {
        let both = Modifiers::CTRL | Modifiers::COMMAND;
        self.window.press(both, Key::A);
        self.type_letters(text);
    }
}

#[test]
fn a_formula_is_typed_by_hand_and_reaches_the_frame() {
    let mut scene = scene();
    let still = drawn(&mut scene.window, 0.5);
    scene.open();
    assert_eq!(scene.formula(0).text(), "value");
    assert_eq!(
        drawn(&mut scene.window, 0.5),
        still,
        "новая формула картинку не меняет"
    );
    // Слово `value` выделено: печатать можно сразу. Размер назван по имени, и мышь не понадобилась.
    scene.type_letters("Scale / 5");
    assert_eq!(scene.formula(0).text(), "Scale / 5");
    assert_eq!(scene.formula(0).links().len(), 1);
    assert!((scene.rotation(0, 0.5) - 30.0).abs() < 1.0);
    assert_ne!(drawn(&mut scene.window, 0.5), still);
    // Весь набор — одна отмена, вместе с самой формулой.
    let undo = scene.window.harness.get_by_label_contains("Undo");
    undo.click();
    scene.window.settle();
    assert_eq!(scene.lead(0), None);
    assert_eq!(drawn(&mut scene.window, 0.5), still);
}

/// Недописанное и кривое в документ не попадает: ручка держится последней понятной формулы.
#[test]
fn a_mistake_is_explained_and_the_last_working_formula_stays() {
    let mut scene = scene();
    scene.open();
    scene.type_letters("20 + 10");
    let turned = drawn(&mut scene.window, 0.5);
    scene.type_letters("+ Scal(");
    assert_eq!(scene.formula(0).text(), "20 + 10");
    assert_eq!(drawn(&mut scene.window, 0.5), turned);
    assert!(scene.has("The last working formula is still used"));
    scene.retype("Scael / 5");
    assert!(scene.has("Nothing is called “Scael”. Did you mean “Scale”?"));
    // Набранное не пропадает, пока его не исправят.
    scene.retype("5");
    assert_eq!(scene.formula(0).text(), "5");
    assert!(!scene.has("The last working formula is still used"));
    // Круг: ручка не может считаться сама от себя.
    scene.retype("Rotation");
    assert_eq!(scene.formula(0).text(), "5");
}

/// Ручку другого клипа выбирают щелчком, и инспектор возвращается к формуле.
#[test]
fn a_control_of_another_clip_is_linked_by_a_click() {
    let mut scene = scene();
    let (first, second) = (scene.clips[0], scene.clips[1]);
    scene.window.app().state.select_clip(second);
    let at = scene.clip(1).start().as_secs_f64() + 0.1;
    scene.window.seek(at);
    scene.open();
    scene.click(PICK);
    assert!(scene.has("Click a control for Rotation"));
    scene.window.app().state.select_clip(first);
    scene.window.settle();
    scene.click("Use Scale in the formula");
    let selected = scene.window.app().state.selection().clips().to_vec();
    assert_eq!(selected, [second], "вернулись к формуле");
    let formula = scene.formula(1);
    assert_eq!(formula.text(), "Scale");
    assert_eq!(formula.links()[0].pieces[0].clip, first);
    // Клавиатура снова у формулы, и курсор стоит за именем.
    scene.type_letters(" / 10");
    assert_eq!(scene.formula(1).text(), "Scale / 10");
    assert_eq!(scene.rotation(1, at), 20.0);
    assert!(!scene.has("Click a control for Rotation"));
}

/// Во время выбора нельзя взять то, от чего вышел бы круг, а отмена ничего не меняет.
#[test]
fn only_suitable_controls_can_be_picked() {
    let mut scene = scene();
    scene.open();
    scene.click(PICK);
    assert!(!scene.has("Use Rotation in the formula"));
    assert!(scene.has("Use Scale in the formula"));
    assert!(scene.has("Use Position in the formula"));
    scene.click("Cancel");
    assert!(!scene.has("Use Scale in the formula"));
    assert_eq!(scene.formula(0).text(), "value");
}

/// В ключи и обратно одной кнопкой: формула никуда не делась.
#[test]
fn a_formula_is_baked_and_turned_on_again() {
    let mut scene = scene();
    scene.open();
    scene.type_letters("Scale / 5 + shake(2, 5)");
    let before = scene.window.app().document().clone();
    let shown = drawn(&mut scene.window, 0.5);
    scene.click("Turn into keyframes");
    assert!(!scene.lead(0).unwrap().is_on);
    assert!(scene.clip(0).keyframe_track(ROTATION).is_some());
    let baked = drawn(&mut scene.window, 0.5);
    assert!((baked.rotation_degrees - shown.rotation_degrees).abs() < 0.5);
    assert!(scene.has("Keyframes are in charge"));
    scene.window.click_control("Formula");
    assert!(*scene.window.app().document() == before);
    scene.click("Remove formula");
    assert_eq!(scene.lead(0), None);
}

#[test]
fn an_example_is_put_in_by_a_click() {
    let mut scene = scene();
    scene.open();
    scene.click("Examples and functions");
    let example = "value + time * 10: Keeps moving: 10 more every second";
    scene.click(example);
    assert_eq!(scene.formula(0).text(), "value + time * 10");
    assert_eq!(scene.rotation(0, 1.0), 10.0);
    // Пример для переключателя числу не предлагают.
    scene.click("Examples and functions");
    let flag = scene
        .window
        .harness
        .query_by_label_contains("time % 1 < 0.5");
    assert!(flag.is_none());
}

/// Ползунок такой ручки ставит то, что человек хочет увидеть: сколько прибавит формула, он знать не обязан.
#[test]
fn the_slider_still_works_when_the_own_value_takes_part() {
    let mut scene = scene();
    scene.open();
    scene.type_letters("value + 30");
    assert_eq!(scene.rotation(0, 0.5), 30.0);
    let slider = scene
        .window
        .harness
        .get_by_role_and_label(Role::Slider, "Rotation");
    let middle = slider.rect().center();
    scene
        .window
        .click_at(middle, egui::PointerButton::Primary, Modifiers::NONE);
    scene.window.settle();
    let shown = scene.rotation(0, 0.5);
    assert!(shown.abs() < 3.0, "{shown}");
    let own = scene.clip(0).style().rotation;
    assert!((own + 30.0 - shown).abs() < 0.1, "{own}");
}

/// Колесо крутит инспектор и тогда, когда клавиатура у формулы, которую только что открыли настоящей мышью.
#[test]
fn the_wheel_scrolls_while_a_formula_is_typed() {
    let mut scene = scene();
    let place = |scene: &Scene, label: &str| scene.window.harness.get_by_label(label).rect();
    let diamond = place(&scene, "Add Rotation keyframe at the playhead").center();
    let secondary = egui::PointerButton::Secondary;
    scene.window.click_at(diamond, secondary, Modifiers::NONE);
    scene.window.settle();
    let row = place(&scene, "Formula\u{2026}").center();
    let primary = egui::PointerButton::Primary;
    scene.window.click_at(row, primary, Modifiers::NONE);
    scene.window.settle();
    let before = place(&scene, "Formula text");
    let pointer = before.center_top() - egui::vec2(0.0, 40.0);
    scene.window.harness.event(Event::PointerMoved(pointer));
    scene.window.harness.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -40.0),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
    });
    for _ in 0..10 {
        scene.window.settle();
    }
    assert_eq!(scene.window.harness.ctx.dragged_id(), None);
    let after = place(&scene, "Formula text");
    assert!(after.top() < before.top() - 30.0, "{before} и {after}");
}

/// Формулу открыли у нижнего края: инспектор прокрутился, и кнопки под ней видны.
#[test]
fn an_opened_formula_shows_its_buttons() {
    let mut scene = scene();
    let diamond = |scene: &Scene| {
        let label = "Add Opacity keyframe at the playhead";
        scene.window.harness.get_by_label(label).rect()
    };
    // Нижний край окна проходит сразу под ручкой.
    let height = diamond(&scene).bottom() + 40.0;
    scene
        .window
        .harness
        .set_size(egui::vec2(1360.0, height.max(400.0)));
    scene.window.settle();
    scene
        .window
        .harness
        .get_by_label("Add Opacity keyframe at the playhead")
        .click_secondary();
    scene.window.settle();
    scene.click("Formula\u{2026}");
    for _ in 0..20 {
        scene.window.settle();
    }
    let bottom = scene.window.harness.ctx.content_rect().bottom();
    let button = scene.window.harness.get_by_label("Remove formula").rect();
    assert!(button.bottom() < bottom, "{button} ниже {bottom}");
}
