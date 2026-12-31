//! Маски и режимы наложения в настоящем окне: инспектор, ручки в просмотре, клавиши, отмена.
use super::editing_tests::{PRIMARY, Window, seconds};
use crate::model::{
    blend::BlendMode,
    creative::EffectKind,
    effects::BuiltInEffect,
    ids::ClipId,
    keyframe::KeyframeParameter,
    mask::{Mask, MaskAnchor, MaskOperation, MaskParameter, MaskShape},
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2, accesskit::Role};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

/// Окно с выделенным клипом; инспектор виден целиком.
fn opened() -> (Window, ClipId) {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1360.0, 1700.0));
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    (window, clip)
}

fn masks(window: &Window, clip: ClipId) -> Vec<Mask> {
    let document = window.harness.state().document();
    let clip = document.clip(clip).unwrap();
    clip.all_masks().map(|(_, mask)| mask.clone()).collect()
}

fn add(window: &mut Window, shape: &str) {
    window.click("Add mask");
    window.click(shape);
}

/// Середина кадра: он стоит посередине области просмотра.
fn middle(window: &Window) -> Pos2 {
    window
        .harness
        .get_by_label("Mask on the frame")
        .rect()
        .center()
}

fn button(window: &mut Window, at: Pos2, pressed: bool) {
    window.harness.event(Event::PointerButton {
        pos: at,
        button: PRIMARY,
        pressed,
        modifiers: Modifiers::NONE,
    });
    window.harness.step();
}

pub(super) fn drag(window: &mut Window, from: Pos2, by: Vec2) {
    window.harness.event(Event::PointerMoved(from));
    window.harness.step();
    button(window, from, true);
    for share in [0.3, 0.7, 1.0] {
        window.harness.event(Event::PointerMoved(from + by * share));
        window.harness.step();
    }
    button(window, from + by, false);
    window.settle();
}

fn click(window: &mut Window, at: Pos2) {
    window.click_at(at, PRIMARY, Modifiers::NONE);
}

fn value(mask: &Mask, parameter: MaskParameter) -> f32 {
    mask.values().get(parameter)
}

#[test]
fn a_shape_is_added_opened_and_dragged_as_one_undo() {
    let (mut window, clip) = opened();
    add(&mut window, "Rectangle");
    let added = masks(&window, clip);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].shape(), MaskShape::Rectangle);
    assert_eq!(window.app().state.mask_tool.edited(), Some(added[0].id()));
    let center = middle(&window);
    drag(
        &mut window,
        center + Vec2::new(12.0, 9.0),
        Vec2::new(60.0, -30.0),
    );
    let moved = masks(&window, clip).remove(0);
    let (x, y) = (
        value(&moved, MaskParameter::PositionX),
        value(&moved, MaskParameter::PositionY),
    );
    assert!(x > 60.0 && (x / -y - 2.0).abs() < 1e-3, "{x} {y}");
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(masks(&window, clip), added, "перенос — одна отмена");
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(masks(&window, clip), vec![]);
    assert!(!window.app().state.mask_tool.is_open(), "маски больше нет");
}

#[test]
fn escape_returns_a_dragged_mask_and_the_button_still_held_changes_nothing() {
    let (mut window, clip) = opened();
    add(&mut window, "Circle");
    let before = masks(&window, clip);
    let center = middle(&window);
    window.harness.event(Event::PointerMoved(center));
    window.harness.step();
    button(&mut window, center, true);
    window
        .harness
        .event(Event::PointerMoved(center + Vec2::splat(40.0)));
    window.harness.step();
    assert_ne!(masks(&window, clip), before);
    window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(masks(&window, clip), before);
    window
        .harness
        .event(Event::PointerMoved(center + Vec2::splat(80.0)));
    window.harness.step();
    button(&mut window, center + Vec2::splat(80.0), false);
    assert_eq!(masks(&window, clip), before);
    assert!(window.app().state.mask_tool.is_open());
    window.press(Modifiers::NONE, Key::Escape);
    assert!(
        !window.app().state.mask_tool.is_open(),
        "второй Escape закрывает маску"
    );
}

/// Контур: щелчки, изгиб протяжкой, отмена точки, замыкание — и только тогда правка документа.
#[test]
fn a_contour_is_drawn_point_by_point() {
    let (mut window, clip) = opened();
    add(&mut window, "Contour");
    let center = middle(&window);
    let places =
        [(-80.0, -60.0), (80.0, -60.0), (90.0, 50.0)].map(|(x, y)| center + Vec2::new(x, y));
    click(&mut window, places[0]);
    click(&mut window, places[1]);
    click(&mut window, center);
    window.press(Modifiers::CTRL, Key::Z);
    let drawn = |window: &mut Window| {
        let draft = window.app().state.mask_tool.draft();
        draft.map(|draft| draft.points().len())
    };
    assert_eq!(
        drawn(&mut window),
        Some(2),
        "отмена убрала точку, а не правку документа"
    );
    drag(&mut window, places[2], Vec2::new(0.0, 30.0));
    assert_eq!(
        masks(&window, clip),
        vec![],
        "недорисованного контура в документе нет"
    );
    click(&mut window, places[0]);
    let mask = masks(&window, clip).remove(0);
    let points = mask.contour().points();
    assert_eq!(points.len(), 3);
    assert!(points[0].is_corner() && points[1].is_corner() && !points[2].is_corner());
    assert_eq!(window.app().state.mask_tool.edited(), Some(mask.id()));

    // Щелчок по стороне ставит точку, правый щелчок по ней — убирает.
    let side = places[0].lerp(places[1], 0.5);
    click(&mut window, side);
    assert_eq!(masks(&window, clip)[0].contour().points().len(), 4);
    window.click_at(side, PointerButton::Secondary, Modifiers::NONE);
    window.click("Delete point");
    assert_eq!(masks(&window, clip)[0].contour(), mask.contour());
}

#[test]
fn an_unfinished_contour_is_dropped_by_escape_and_closed_by_enter() {
    let (mut window, clip) = opened();
    for (key, expected) in [(Key::Escape, 0), (Key::Enter, 1)] {
        add(&mut window, "Contour");
        let center = middle(&window);
        for (x, y) in [(-50.0, -50.0), (50.0, -50.0), (0.0, 50.0)] {
            click(&mut window, center + Vec2::new(x, y));
        }
        window.press(Modifiers::NONE, key);
        assert_eq!(masks(&window, clip).len(), expected, "{key:?}");
        assert!(window.app().state.mask_tool.draft().is_none());
    }
}

/// Delete относится к тому, чего касались последним: к маске или к клипу.
#[test]
fn delete_removes_the_mask_first_and_the_clip_after_a_click_on_it() {
    let (mut window, clip) = opened();
    add(&mut window, "Circle");
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(masks(&window, clip), vec![]);
    assert!(window.app().document().clip(clip).is_some());
    add(&mut window, "Circle");
    window.app().state.select_clip(clip);
    window.settle();
    window.press(Modifiers::NONE, Key::Delete);
    assert!(window.app().document().clip(clip).is_none());
}

/// Маска на экране и открыта: щелчок мимо фигуры или по кнопкам плеера её не бросает.
#[test]
fn delete_stays_with_the_mask_while_the_player_and_the_inspector_are_used() {
    let elsewhere: [fn(&mut Window); 4] = [
        |window| {
            let beside = middle(window) + Vec2::new(140.0, 0.0);
            click(window, beside);
        },
        |window| {
            let place = middle(window);
            window.click_at(place, egui::PointerButton::Secondary, Modifiers::NONE);
            window.press(Modifiers::NONE, Key::Escape);
        },
        |window| window.click("Next frame"),
        |window| {
            // Занялись клипом, а потом вернулись к ручкам маски.
            let clip = window.app().state.selection().clips()[0];
            window.app().state.select_clip(clip);
            let switch = window
                .harness
                .get_by_role_and_label(Role::CheckBox, "Invert");
            switch.click();
            window.settle();
        },
    ];
    for (index, step) in elsewhere.into_iter().enumerate() {
        let (mut window, clip) = opened();
        add(&mut window, "Circle");
        step(&mut window);
        assert!(window.app().state.mask_tool.is_open(), "шаг {index}");
        window.press(Modifiers::NONE, Key::Delete);
        assert!(
            window.app().document().clip(clip).is_some(),
            "шаг {index}: удалён клип"
        );
        assert_eq!(masks(&window, clip), vec![], "шаг {index}");
    }
}

#[test]
fn delete_under_the_hand_removes_nothing() {
    let (mut window, clip) = opened();
    add(&mut window, "Circle");
    let center = middle(&window);
    button(&mut window, center, true);
    window
        .harness
        .event(egui::Event::PointerMoved(center + Vec2::new(20.0, 0.0)));
    window.harness.step();
    for key in [Key::Delete, Key::Backspace] {
        window.app().state.last_notice = None;
        window.press(Modifiers::NONE, key);
        let notice = window.app().state.last_notice.clone();
        assert!(notice.is_some(), "{key:?}: промолчали");
    }
    button(&mut window, center + Vec2::new(20.0, 0.0), false);
    let left = masks(&window, clip);
    assert!(value(&left[0], MaskParameter::PositionX) > 0.0);
}

/// Обрезка и маска — две разные правки, хотя кнопку маски нажали посреди обрезки.
#[test]
fn a_mask_added_while_cropping_finishes_the_crop_first() {
    let (mut window, clip) = opened();
    window.press(Modifiers::SHIFT, Key::C);
    assert!(window.app().state.canvas.crop_subject().is_some());
    add(&mut window, "Circle");
    assert!(window.app().state.canvas.crop_subject().is_none());
    assert!(!window.app().controller.gesture_active());
    let center = middle(&window);
    drag(&mut window, center, Vec2::new(30.0, 0.0));
    assert!(value(&masks(&window, clip)[0], MaskParameter::PositionX) > 0.0);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(
        value(&masks(&window, clip)[0], MaskParameter::PositionX),
        0.0
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(masks(&window, clip), vec![]);
}

#[test]
fn a_contour_is_not_started_on_a_hidden_track() {
    let (mut window, clip) = opened();
    let track = {
        let mut tracks = window.app().document().tracks().iter();
        tracks
            .find(|track| track.clip(clip).is_some())
            .unwrap()
            .id()
    };
    let state = crate::model::project::TrackState::Visibility(false);
    let hide = crate::editor::EditorCommand::SetTrackState { track, state };
    window.app().controller.apply(hide).unwrap();
    window.settle();
    add(&mut window, "Contour");
    assert!(!window.app().state.mask_tool.is_open());
}

#[test]
fn settings_of_the_mask_are_edited_in_the_inspector() {
    let (mut window, clip) = opened();
    add(&mut window, "Circle");
    assert!(
        window.harness.query_by_label("Subtract").is_none(),
        "складывать не с чем"
    );
    for label in ["Invert", "Fixed in frame"] {
        let switch = window.harness.get_by_role_and_label(Role::CheckBox, label);
        switch.click();
        window.settle();
    }
    let first = masks(&window, clip).remove(0);
    assert!(first.settings().inverted);
    assert_eq!(first.settings().anchor, MaskAnchor::Frame);
    window.click("Circle mask");
    assert!(!masks(&window, clip)[0].settings().enabled);
    add(&mut window, "Line");
    window.click("Subtract");
    let second = masks(&window, clip).remove(1);
    assert_eq!(second.settings().operation, MaskOperation::Subtract);
    // Открыта всегда одна: щелчок по имени первой закрывает вторую.
    window.click("Circle");
    assert_eq!(window.app().state.mask_tool.edited(), Some(first.id()));
}

/// Ползунок и форма анимируются ромбиком, как остальные ручки.
#[test]
fn mask_knobs_and_the_path_get_keys() {
    let (mut window, clip) = opened();
    add(&mut window, "Contour");
    let center = middle(&window);
    let places =
        [(-80.0, -60.0), (80.0, -60.0), (0.0, 70.0)].map(|(x, y)| center + Vec2::new(x, y));
    for place in places {
        click(&mut window, place);
    }
    window.press(Modifiers::NONE, Key::Enter);
    window.seek(1.0);
    window.click("Add Contour: Path keyframe at the playhead");
    window.click("Add Contour: Feather keyframe at the playhead");
    window.seek(3.0);
    drag(&mut window, places[0], Vec2::new(-30.0, 0.0));
    let track = window
        .harness
        .get_by_role_and_label(Role::Slider, "Feather");
    let rect = track.rect();
    click(&mut window, Pos2::new(rect.center().x, rect.center().y));
    let mask = masks(&window, clip).remove(0);
    let times = |parameter| {
        let parameter = KeyframeParameter::Mask {
            mask: mask.id(),
            parameter,
        };
        let document = window.harness.state().document();
        let track = document
            .clip(clip)
            .unwrap()
            .keyframe_track(parameter)
            .unwrap();
        track.keys().iter().map(|key| key.at).collect::<Vec<_>>()
    };
    for parameter in [MaskParameter::Path, MaskParameter::Feather] {
        assert_eq!(
            times(parameter),
            [seconds(1.0), seconds(3.0)],
            "{parameter:?}"
        );
    }
    let left = |at| mask.contour_at(seconds(at)).points()[0].position.x;
    assert!(
        left(3.0) < left(2.0) && left(2.0) < left(1.0),
        "форма перетекает"
    );
}

#[test]
fn an_effect_has_masks_of_its_own() {
    let (mut window, clip) = opened();
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    window.app().add_effect_to_selection(blur);
    window.settle();
    window.click("Limit the effect with a mask");
    window.click("Circle");
    let document = window.harness.state().document();
    let shown = document.clip(clip).unwrap();
    assert!(shown.masks().masks().is_empty());
    let effect = &shown.effects().instances()[0];
    assert_eq!(effect.masks().masks().len(), 1);
    let id = effect.masks().masks()[0].id();
    assert_eq!(window.app().state.mask_tool.edited(), Some(id));
    // Маска открылась в просмотре, а «Готово» возвращает рамку клипа.
    middle(&window);
    window.click("Finish mask");
    assert!(window.harness.query_by_label("Mask on the frame").is_none());
}

#[test]
fn another_clip_closes_the_mask_and_crop_replaces_it() {
    let (mut window, _) = opened();
    add(&mut window, "Circle");
    window.press(Modifiers::SHIFT, Key::C);
    assert!(!window.app().state.mask_tool.is_open());
    window.press(Modifiers::NONE, Key::Enter);
    add(&mut window, "Rectangle");
    window.app().state.clear_selection();
    window.settle();
    assert!(!window.app().state.mask_tool.is_open());
}

/// Наведение показывает режим в просмотре, но документ и история о нём не знают.
#[test]
fn hovering_a_blend_mode_shows_it_without_touching_the_document() {
    let (mut window, clip) = opened();
    let shown = |window: &mut Window| {
        let state = window.app().fake_playback().state();
        state.timeline.visual_tracks[0].clips[0].blend
    };
    let list = window
        .harness
        .get_all_by_role(Role::ComboBox)
        .find(|list| list.accesskit_node().value().as_deref() == Some("Normal"))
        .expect("нет списка режимов наложения")
        .rect()
        .center();
    click(&mut window, list);
    let row = window.harness.get_by_label("Multiply").rect().center();
    let revision = window.app().controller.revision();
    window.harness.event(Event::PointerMoved(row));
    window.settle();
    assert_eq!(
        shown(&mut window),
        media_engine::timeline::BlendMode::Multiply
    );
    assert_eq!(window.app().controller.revision(), revision);
    window
        .harness
        .event(Event::PointerMoved(Pos2::new(5.0, 5.0)));
    window.settle();
    assert_eq!(
        shown(&mut window),
        media_engine::timeline::BlendMode::Normal
    );
    click(&mut window, row);
    let blend = |window: &mut Window| window.app().document().clip(clip).unwrap().style().blend;
    assert_eq!(blend(&mut window), BlendMode::Multiply);
    assert_eq!(
        shown(&mut window),
        media_engine::timeline::BlendMode::Multiply
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(blend(&mut window), BlendMode::Normal);
}

/// Точка контура, которую поставили или взяли, и есть выбранное: Delete убирает её, а не всю маску. Без трёх точек контура нет.
#[test]
fn delete_takes_the_contour_point_and_not_the_mask() {
    let (mut window, clip) = opened();
    add(&mut window, "Contour");
    let center = middle(&window);
    let places =
        [(-80.0, -60.0), (80.0, -60.0), (90.0, 50.0)].map(|(x, y)| center + Vec2::new(x, y));
    for place in places {
        click(&mut window, place);
    }
    click(&mut window, places[0]);
    let drawn = |window: &Window| masks(window, clip)[0].contour().clone();
    let before = drawn(&window);
    let side = places[0].lerp(places[1], 0.5);
    click(&mut window, side);
    assert_eq!(drawn(&window).points().len(), 4);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(drawn(&window), before);
    // Дальше не о маске: её точку убрали, а другой не выбирали.
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(drawn(&window), before);

    click(&mut window, side);
    click(&mut window, places[2]);
    window.press(Modifiers::NONE, Key::Delete);
    let left = drawn(&window);
    assert_eq!(left.points().len(), 3);
    assert!(
        !left.points().contains(&before.points()[2]),
        "убрана другая"
    );
    click(&mut window, places[0]);
    window.app().state.last_notice = None;
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(drawn(&window), left);
    assert!(window.app().state.last_notice.is_some(), "промолчали");
}

/// Нажали на сторону контура, и точка встала под рукой, а Escape её убрал. Выбирали её, а не ту, что стоит под тем же номером теперь.
/// Взялись за готовую точку и передумали — выбор жеста тоже кончился.
#[test]
fn escape_ends_the_choice_the_gesture_has_made() {
    let (mut window, clip) = opened();
    add(&mut window, "Contour");
    let center = middle(&window);
    let corners = [(-80.0, -60.0), (80.0, -60.0), (80.0, 60.0), (-80.0, 60.0)];
    let places = corners.map(|(x, y)| center + Vec2::new(x, y));
    for place in places {
        click(&mut window, place);
    }
    click(&mut window, places[0]);
    let drawn = |window: &Window| masks(window, clip)[0].contour().clone();
    let before = drawn(&window);
    assert_eq!(before.points().len(), 4);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for (place, held) in [(places[0].lerp(places[1], 0.5), 5), (places[1], 4)] {
        window.harness.event(Event::PointerMoved(place));
        window.harness.event(button(place, true));
        window
            .harness
            .event(Event::PointerMoved(place + Vec2::new(0.0, 20.0)));
        window.harness.step();
        assert_eq!(drawn(&window).points().len(), held);
        window.press(Modifiers::NONE, Key::Escape);
        window.harness.event(button(place, false));
        window.settle();
        assert_eq!(drawn(&window), before, "жест не отменился");
        window.app().state.last_notice = None;
        window.press(Modifiers::NONE, Key::Delete);
        assert_eq!(drawn(&window), before, "стёрта прежняя точка");
        assert!(window.app().state.last_notice.is_some(), "промолчали");
    }
}
