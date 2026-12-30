//! Подсветка программ и работа веток в одном окне: отметки «Take changes» и чужая рамка стоят на одном клипе, а в ветку приводят
//! и меню, и Show.
use super::*;
use crate::{
    app::variant_panel_tests::{compared, is_shown, is_ticked, open_menu, tick, wait},
    state::variants::ClipMark,
};
use egui::{Shape, StrokeKind, epaint::RectShape};
use protocol::{Place, VariantId};

const ROTATION: &str = "Take rotation 0° → 15°";

/// Окно с открытой «Take changes» и клип, который ветка поменяла.
fn taking() -> (Desk, ClipId, VariantId) {
    let (window, changed, bright) = compared();
    (Desk::around(window), changed, bright)
}

/// Программа указала на клип, о котором как раз решают. Отмеченное и снятые галочки остаются, Show панели не закрывает, а принятое
/// ложится одной отменой. И чужая подсветка принятием не гаснет.
#[test]
fn a_highlight_and_the_taken_work_do_not_disturb_each_other() {
    let (mut desk, changed, _) = taking();
    tick(desk.window(), ROTATION);
    let at = json!({ "object": clip(changed) });
    for is_opened in [true, false] {
        desk.point(at.clone(), "too bright");
        wait(desk.window());
        let state = &desk.app().state;
        assert!(state.pointing.at_clip(changed).is_some());
        assert_eq!(state.variants.mark_of(changed), Some(ClipMark::Changed));
        if is_opened {
            desk.window().click("Show");
            assert_eq!(desk.state().chosen.clips, [clip(changed)]);
        }
        assert!(!is_ticked(desk.window(), ROTATION), "галочка вернулась");
        assert!(is_shown(desk.window(), "Take 1 change"));
    }
    desk.window().click("Take 1 change");
    let opacity = |desk: &mut Desk| {
        let taken = desk.app().document().clip(changed).unwrap();
        taken.style().opacity
    };
    assert_eq!(opacity(&mut desk), 40.0);
    let state = &desk.app().state;
    assert_eq!(state.variants.mark_of(changed), None);
    assert!(state.pointing.at_clip(changed).is_some());
    desk.window().press(egui::Modifiers::CTRL, egui::Key::Z);
    assert_eq!(opacity(&mut desk), 100.0);
}

/// Обе рамки цвета акцента: легли бы они друг на друга, чужой не было бы видно.
#[test]
fn both_frames_of_one_clip_are_seen() {
    let (mut desk, changed, _) = taking();
    desk.point(json!({ "object": clip(changed) }), "too bright");
    wait(desk.window());
    let window = desk.window();
    let accent = window.app().config.theme.accent;
    let output = window.harness.output();
    let painted = || output.shapes.iter().map(|clipped| &clipped.shape);
    let mark = painted().find_map(|shape| match shape {
        Shape::Rect(RectShape {
            rect,
            stroke,
            stroke_kind: StrokeKind::Outside,
            ..
        }) if stroke.color == accent => Some(rect.expand(stroke.width)),
        _ => None,
    });
    let mark = mark.expect("отметки ветки нет");
    let mut dashes = painted().filter_map(|shape| match shape {
        Shape::LineSegment { points, stroke } if stroke.color == accent => {
            Some((points[0].y.max(points[1].y), stroke.width / 2.0))
        }
        _ => None,
    });
    let above = |(bottom, half): (f32, f32)| bottom + half <= mark.top();
    assert!(dashes.any(above), "рамки легли друг на друга");
}

/// В ветку приводят и меню, и Show. Окно после них одинаково до последнего поля: дорога одна.
#[test]
fn show_opens_a_variant_the_way_the_menu_does() {
    let roads: [&dyn Fn(&mut Desk); 2] = [&|desk| desk.window().click("Show"), &|desk| {
        open_menu(desk.window());
        let row = desk.window().harness.get_by_label_contains("Bright, ");
        row.click();
    }];
    let [shown, chosen] = roads.map(|road| {
        let (mut desk, changed, bright) = taking();
        desk.app().state.select_clip(changed);
        let place = Place::root(bright);
        desk.done("window.point_at", json!({ "place": place, "at": "place" }));
        desk.window().settle();
        assert!(desk.reads("suggests looking at variant “Bright”"));
        road(&mut desk);
        wait(desk.window());
        assert_eq!(desk.state().place, place);
        assert!(desk.app().state.pointing.is_empty(), "подпись осталась");
        assert!(desk.app().state.variants.taking.is_none());
        everything_but_time(desk.app())
    });
    assert_eq!(shown, chosen);
}
