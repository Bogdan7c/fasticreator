//! Инструменты цвета в живом окне: вкладки, общий график, оттенки по кругу, диапазоны и сетка.
use super::{
    editing_tests::{PRIMARY, Window},
    random_edits_tests::drag,
    shape_knob_tests::{editor, value, window_with},
};
use crate::{model::ids::ClipId, test_support::knob, workspace::scopes::ScopeKind};
use effect_catalog::{CurveEnds, KnobValue};
use egui::{Event, Key, Modifiers, PointerButton, Rect, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable as _;
use media_engine::timeline::VideoEffect;

fn corrected(page: &str) -> (Window, ClipId) {
    let (mut window, clip) = window_with("correction");
    window.harness.set_size(vec2(1600.0, 1100.0));
    window.settle();
    choose(&mut window, page);
    (window, clip)
}

/// Вкладка, кружок или сегмент с таким названием. У графика имя то же, но он гораздо выше.
fn choose(window: &mut Window, label: &str) {
    let found = window
        .harness
        .get_all_by_role_and_label(Role::Button, label);
    found
        .min_by(|a, b| a.rect().height().total_cmp(&b.rect().height()))
        .unwrap()
        .click();
    window.settle();
}

/// Редактор ручки: график или круг.
fn pad(window: &Window, label: &str) -> Rect {
    let found = window
        .harness
        .get_all_by_role_and_label(Role::Button, label);
    let rects = found.map(|node| node.rect());
    rects
        .max_by(|a, b| a.height().total_cmp(&b.height()))
        .unwrap()
}

fn is_shown(window: &Window, label: &str) -> bool {
    window.harness.query_all_by_label(label).next().is_some()
}

fn curve(window: &Window, clip: ClipId, name: &str) -> Vec<[f32; 2]> {
    match value(window, clip, name) {
        KnobValue::Curve(curve) => curve.points().to_vec(),
        other => panic!("{name} — кривая, а не {other:?}"),
    }
}

/// Значение ручки, с которым кадр рисует движок.
fn drawn(window: &Window, clip: ClipId, name: &str) -> KnobValue {
    let playback = window.harness.state().fake_playback();
    let timeline = playback.state().timeline.clone();
    let shown = timeline.visual_clip(clip.value()).unwrap();
    let effects = shown.effects.at(shown.range.start);
    let VideoEffect::Catalog { settings, .. } = &effects[0].effect else {
        panic!("коррекция — эффект каталога");
    };
    settings.value(knob(name)).unwrap().clone()
}

#[test]
fn every_tool_has_its_own_tab_and_mix_is_always_there() {
    let (mut window, _) = corrected("Curves");
    assert!(is_shown(&window, "Master") && !is_shown(&window, "Global color"));
    for (page, own) in [
        ("Hue", "Hue → Hue"),
        ("Ranges", "Skin"),
        ("Warper", "Drag a point"),
        ("Wheels", "Global color"),
    ] {
        choose(&mut window, page);
        if page != "Warper" {
            assert!(is_shown(&window, own), "{page}");
        }
        assert!(!is_shown(&window, "Master"), "{page}");
        assert!(is_shown(&window, "Mix"), "{page}");
    }
}

#[test]
fn curves_share_one_graph_and_each_keeps_its_own_shape() {
    let (mut window, clip) = corrected("Curves");
    choose(&mut window, "Blue");
    let plot = pad(&window, "Blue");
    let start = plot.lerp_inside(vec2(0.5, 0.5));
    let end = plot.lerp_inside(vec2(0.5, 0.3));
    drag(&mut window, start, &[end], Modifiers::NONE);
    let bent = curve(&window, clip, "blue");
    assert!(bent.len() == 3 && bent[1][1] > 0.65, "{bent:?}");
    assert_eq!(curve(&window, clip, "master").len(), 2);
    let KnobValue::Curve(shown) = drawn(&window, clip, "blue") else {
        panic!("кривая");
    };
    assert_eq!(shown.points(), bent, "движок рисует ту же кривую");
    // Другая кривая открывается на том же месте.
    choose(&mut window, "Luma");
    assert_eq!(pad(&window, "Luma"), plot);
    choose(&mut window, "Blue");
    window.click("Reset Blue");
    assert_eq!(curve(&window, clip, "blue"), [[0.0, 0.0], [1.0, 1.0]]);
}

#[test]
fn a_hue_is_pulled_on_its_colour_and_undone_in_one_step() {
    let (mut window, clip) = corrected("Hue");
    let calm = curve(&window, clip, "hue-saturation");
    let plot = editor(&mut window, "Hue → Saturation");
    // Поле вокруг графика — 8 точек. Синяя точка стоит на двух третях круга.
    let area = plot.shrink(8.0);
    let blue = area.lerp_inside(vec2(0.667, 0.5));
    let pressed = |pressed| Event::PointerButton {
        pos: blue,
        button: PRIMARY,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.harness.event(Event::PointerMoved(blue));
    window.harness.event(pressed(true));
    window.settle();
    let scope = window.app().state.scopes.adjusting;
    assert_eq!(scope, Some(ScopeKind::Vectorscope));
    window.harness.event(pressed(false));
    window.settle();
    let up = area.lerp_inside(vec2(0.667, 0.1));
    drag(&mut window, blue, &[up], Modifiers::NONE);
    let pulled = curve(&window, clip, "hue-saturation");
    assert_eq!(pulled.len(), calm.len(), "новая точка не понадобилась");
    assert!(pulled[4][1] > 0.7, "{pulled:?}");
    let KnobValue::Curve(shown) = drawn(&window, clip, "hue-saturation") else {
        panic!("кривая");
    };
    assert_eq!(
        (shown.points(), shown.ends()),
        (&pulled[..], CurveEnds::Joined)
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(curve(&window, clip, "hue-saturation"), calm);
}

#[test]
fn a_range_is_chosen_by_its_colour() {
    let (mut window, clip) = corrected("Ranges");
    choose(&mut window, "Skin");
    let slider = |window: &Window, name: &str| {
        let node = window.harness.get_by_role_and_label(Role::Slider, name);
        node.rect()
    };
    let place = slider(&window, "Saturation");
    let start = place.center();
    drag(
        &mut window,
        start,
        &[start + vec2(place.width() / 4.0, 0.0)],
        Modifiers::NONE,
    );
    let KnobValue::Vector4([center, hue, saturation, brightness]) =
        value(&window, clip, "range-skin")
    else {
        panic!("диапазон — четыре числа");
    };
    assert_eq!((center, hue, brightness), (0.08, 0.0, 0.0));
    assert!((0.3..0.7).contains(&saturation), "{saturation}");
    assert_eq!(
        drawn(&window, clip, "range-skin"),
        value(&window, clip, "range-skin")
    );
    assert_eq!(
        value(&window, clip, "range-red"),
        KnobValue::Vector4([0.0; 4])
    );
    window.click("Reset Skin");
    let calm = KnobValue::Vector4([0.08, 0.0, 0.0, 0.0]);
    assert_eq!(value(&window, clip, "range-skin"), calm);
}

#[test]
fn a_warper_node_follows_the_mouse_and_returns_on_a_right_click() {
    let (mut window, clip) = corrected("Warper");
    let pad = pad(&window, "Warper");
    let shifts = |window: &Window| match value(window, clip, "warper") {
        KnobValue::Grid(grid) => grid.shifts().to_vec(),
        other => panic!("сетка, а не {other:?}"),
    };
    // Средний узел красного луча: на две трети радиуса выше середины.
    let radius = pad.height() / 2.0 - 16.0;
    let red = pad.center() - vec2(0.0, radius * 2.0 / 3.0);
    let to = red + vec2(radius * 0.2, 0.0);
    drag(&mut window, red, &[to], Modifiers::NONE);
    let after = shifts(&window);
    let [blue, up] = after[12 + 3];
    assert!((blue - 0.2).abs() < 0.03 && up.abs() < 0.03, "{blue} {up}");
    let others = after.iter().filter(|shift| **shift != [0.0; 2]).count();
    assert_eq!(others, 1, "остальные узлы на месте");
    assert_eq!(
        drawn(&window, clip, "warper"),
        value(&window, clip, "warper")
    );
    window.click_at(to, PointerButton::Secondary, Modifiers::NONE);
    assert!(shifts(&window).iter().all(|shift| *shift == [0.0; 2]));
}

/// Кривая анимируется как любая ручка: между ключами она на полпути.
#[test]
fn a_hue_curve_is_animated() {
    let (mut window, clip) = corrected("Hue");
    window.click("Add Color correction: Hue → Hue keyframe at the playhead");
    window.seek(1.0);
    let area = editor(&mut window, "Hue → Hue").shrink(8.0);
    let green = area.lerp_inside(vec2(0.333, 0.5));
    let up = area.lerp_inside(vec2(0.333, 0.0));
    drag(&mut window, green, &[up], Modifiers::NONE);
    let document = window.harness.state().document();
    let clip = document.clip(clip).unwrap();
    let effect = &clip.effects().instances()[0];
    let height = |second| {
        let at = clip.local_time(super::editing_tests::seconds(second));
        match effect.value_at(knob("hue-turn"), at) {
            Some(KnobValue::Curve(curve)) => curve.points()[2][1],
            other => panic!("кривая, а не {other:?}"),
        }
    };
    assert!(height(1.0) > 0.9 && (height(0.5) - height(1.0) / 2.0).abs() < 0.02);
}
