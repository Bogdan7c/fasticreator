//! Кривая, градиент и сетка в живом окне: правка мышью доходит до документа и до движка, а
//! отменяется одним шагом.
use super::{
    editing_tests::{PRIMARY, Window},
    random_edits_tests::drag,
};
use crate::{
    editor::EditorCommand,
    model::{creative::EffectKind, ids::ClipId},
    test_support::knob,
};
use effect_catalog::built_in;
use egui::{Key, Modifiers, PointerButton, Pos2, Rect, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use media_engine::timeline::VideoEffect;
use property::KnobValue;

/// Окно, где на выделенном клипе стоит встроенный эффект.
pub(super) fn window_with(effect: &str) -> (Window, ClipId) {
    let mut window = Window::new();
    let clip = window.video(0);
    let effect = built_in::effect(knob(effect)).unwrap();
    window
        .app()
        .controller
        .apply(EditorCommand::AddClipEffect {
            clip,
            kind: EffectKind::from(effect),
            placement: crate::model::creative::EffectPlacement::Last,
        })
        .unwrap();
    window.app().state.select_clip(clip);
    window.settle();
    window.open_inspector_tab("Color");
    let name = built_in::effect(knob(effect.id().as_str())).unwrap().name();
    window
        .harness
        .get_by_role_and_label(Role::RadioButton, name)
        .click();
    window.settle();
    (window, clip)
}

pub(super) fn value(window: &Window, clip: ClipId, name: &str) -> KnobValue {
    let document = window.harness.state().controller.document();
    let instance = &document.clip(clip).unwrap().effects().instances()[0];
    let settings = instance.kind().settings().unwrap();
    settings.value(knob(name)).unwrap().clone()
}

/// Редактор ручки, прокрученный в видимую часть панели.
pub(super) fn editor(window: &mut Window, name: &str) -> Rect {
    // У сегмента, который открывает редактор, имя то же, но он ниже.
    fn find<'a>(window: &'a Window, name: &'a str) -> egui_kittest::Node<'a> {
        let found = window.harness.get_all_by_role_and_label(Role::Button, name);
        found
            .max_by(|a, b| a.rect().height().total_cmp(&b.rect().height()))
            .unwrap()
    }
    find(window, name).scroll_to_me();
    // Прокрутка плавная.
    for _ in 0..30 {
        window.settle();
    }
    find(window, name).rect()
}

fn curve(window: &Window, clip: ClipId) -> Vec<[f32; 2]> {
    let KnobValue::Curve(curve) = value(window, clip, "master") else {
        panic!("общая кривая — кривая");
    };
    curve.points().to_vec()
}

/// Общая кривая, с которой движок рисует клип.
fn drawn_curve(window: &Window, clip: ClipId) -> Vec<[f32; 2]> {
    let timeline = window
        .harness
        .state()
        .fake_playback()
        .state()
        .timeline
        .clone();
    let shown = timeline.visual_clip(clip.value()).unwrap();
    let effects = shown.effects.at(shown.range.start);
    let VideoEffect::Catalog { settings, .. } = &effects[0].effect else {
        panic!("кривые — эффект каталога");
    };
    let Some(KnobValue::Curve(curve)) = settings.value(knob("master")) else {
        panic!("общая кривая — кривая");
    };
    curve.points().to_vec()
}

#[test]
fn a_curve_is_bent_with_the_mouse_and_undone_in_one_step() {
    let (mut window, clip) = window_with("curves");
    let plot = editor(&mut window, "Master");
    let straight = curve(&window, clip);
    assert_eq!(straight, [[0.0, 0.0], [1.0, 1.0]]);

    // Нажали на пустое место и сразу потянули: точка появилась и поехала.
    let start = plot.lerp_inside(egui::vec2(0.3, 0.3));
    let end = plot.lerp_inside(egui::vec2(0.5, 0.2));
    drag(&mut window, start, &[end], Modifiers::NONE);
    let bent = curve(&window, clip);
    assert_eq!(bent.len(), 3, "{bent:?}");
    assert!(
        (bent[1][0] - 0.5).abs() < 0.03 && bent[1][1] > 0.75,
        "{bent:?}"
    );
    assert_eq!(
        drawn_curve(&window, clip),
        bent,
        "движок рисует ту же кривую"
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(curve(&window, clip), straight, "одна отмена");

    window.click_at(start, PRIMARY, Modifiers::NONE);
    assert_eq!(curve(&window, clip).len(), 3);
    window.click_at(start, PointerButton::Secondary, Modifiers::NONE);
    assert_eq!(curve(&window, clip), straight, "правая кнопка убрала точку");
}

#[test]
fn a_gradient_gets_a_new_colour_where_it_is_clicked() {
    let (mut window, clip) = window_with("gradient_map");
    let bar = editor(&mut window, "Colors");
    let stops = |window: &Window| {
        let KnobValue::Gradient(gradient) = value(window, clip, "colors") else {
            panic!("цвета — градиент");
        };
        gradient.stops().to_vec()
    };
    let before = stops(&window);
    window.click_at(
        bar.lerp_inside(egui::vec2(0.25, 0.3)),
        PRIMARY,
        Modifiers::NONE,
    );
    let after = stops(&window);
    assert_eq!(after.len(), before.len() + 1);
    assert!((after[1].at - 0.25).abs() < 0.03, "{after:?}");
}

#[test]
fn a_mesh_node_follows_the_mouse_and_returns_on_a_right_click() {
    let (mut window, clip) = window_with("warp");
    let pad = editor(&mut window, "Mesh");
    let shifts = |window: &Window| {
        let KnobValue::Grid(grid) = value(window, clip, "mesh") else {
            panic!("сетка — сетка");
        };
        grid.shifts().to_vec()
    };
    let calm = shifts(&window);
    // Углы сетки стоят на одинаковом расстоянии от середины: левый верхний ищем по ней.
    let corner = nearest_node(&window, pad);
    let moved = corner + egui::vec2(20.0, 12.0);
    drag(&mut window, corner, &[moved], Modifiers::NONE);
    let after = shifts(&window);
    assert!(after[0][0] > 0.03 && after[0][1] > 0.03, "{after:?}");
    assert_eq!(after[1..], calm[1..], "остальные узлы на месте");
    window.click_at(moved, PointerButton::Secondary, Modifiers::NONE);
    assert_eq!(shifts(&window), calm);
}

/// Левый верхний узел ровной сетки: кадр 16:9 вписан в поле с отступом.
fn nearest_node(window: &Window, pad: Rect) -> Pos2 {
    const MARGIN: f32 = 18.0;
    let document = window.harness.state().controller.document();
    let aspect = document.settings().frame_size().aspect_ratio();
    let room = pad.shrink(MARGIN);
    let width = room.width().min(room.height() * aspect);
    Pos2::new(room.center().x - width / 2.0, room.top())
}
