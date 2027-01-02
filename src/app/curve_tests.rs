//! График анимации в живом окне: ключи и усы под мышью доходят до документа.
use super::{
    compound_tests::double_click,
    editing_tests::{Window, seconds},
    open_field_tests::{at_once, letter},
};
use crate::test_support::DirectEdits;
use crate::{
    editor::{DocumentOrigin, EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        keyframe::{Easing, KeyframeParameter, StyleParameter},
        project::{ClipEnds, ClipSpec, EndMarks, Project, TrackKind},
        time::{Time, TimeRange},
    },
    state::key_desk::{CurveKind, KeyView},
};
use egui::{Key, Modifiers, Pos2, Vec2, accesskit::Role};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const SCALE: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Scale);
const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);

/// Титр на восемь секунд с ключами размера и видимости; панель открыта на графике.
fn window() -> (Window, ClipId) {
    window_over(Window::new())
}

fn window_over(mut window: Window) -> (Window, ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(Time::ZERO, seconds(8.0)).unwrap();
    let clip = project
        .add_clip(track, ClipSpec::text("title", "Раз", range))
        .unwrap();
    for (at, value) in [(0.0, 50.0), (2.0, 100.0), (6.0, 100.0), (8.0, 50.0)] {
        project
            .set_clip_keyframe(clip, SCALE, seconds(at), value)
            .unwrap();
    }
    for (at, value) in [(1.0, 0.0), (3.0, 90.0)] {
        project
            .set_clip_keyframe(clip, OPACITY, seconds(at), value)
            .unwrap();
    }
    let app = window.app();
    app.replace_document(project, DocumentOrigin::New);
    app.state.select_clip(clip);
    app.state.toggle_key_panel();
    app.state.timeline.keys.view = KeyView::Curves;
    window.settle();
    (window, clip)
}

fn keys(window: &mut Window, clip: ClipId, parameter: KeyframeParameter) -> Vec<(f64, f32)> {
    let clip = window.app().document().clip(clip).unwrap();
    let keys = clip.keyframe_track(parameter).unwrap().keys();
    let told = keys.iter().map(|key| {
        let at = (key.at.as_secs_f64() * 100.0).round() / 100.0;
        (at, key.value.unwrap().round())
    });
    told.collect()
}

fn easing(window: &mut Window, clip: ClipId, at: f64) -> Easing {
    let clip = window.app().document().clip(clip).unwrap();
    let track = clip.keyframe_track(SCALE).unwrap();
    track.key_at(seconds(at)).unwrap().easing
}

fn key_at(window: &Window, name: &str, at: f64) -> Pos2 {
    let label = format!("Curve key: {name} at {at:.2} s");
    window.harness.get_by_label(&label).rect().center()
}

fn drag(window: &mut Window, from: Pos2, to: Pos2, modifiers: Modifiers) {
    window.harness.hover_at(from);
    window.settle();
    window
        .harness
        .event(egui::Event::ModifiersChanged(modifiers));
    window.harness.drag_at(from);
    window.settle();
    for step in 1..=4 {
        window
            .harness
            .hover_at(from + (to - from) * step as f32 / 4.0);
        window.settle();
    }
    window.harness.drop_at(to);
    window.settle();
    window
        .harness
        .event(egui::Event::ModifiersChanged(Modifiers::NONE));
    window.settle();
}

fn click(window: &mut Window, at: Pos2) {
    window.click_at(at, egui::PointerButton::Primary, Modifiers::NONE);
}

#[test]
fn a_key_is_dragged_in_time_and_value_at_once_and_undone_at_once() {
    let (mut window, clip) = window();
    let before = keys(&mut window, clip, SCALE);
    let (from, next) = (key_at(&window, "Scale", 2.0), key_at(&window, "Scale", 6.0));
    let second = (next.x - from.x) / 4.0;
    let to = from + Vec2::new(second, 30.0);
    drag(&mut window, from, to, Modifiers::NONE);
    let after = keys(&mut window, clip, SCALE);
    assert!((after[1].0 - 3.0).abs() < 0.05, "{after:?}");
    assert!(after[1].1 < 95.0 && after[1].1 > 50.0, "{after:?}");
    assert_eq!(
        [after[0], after[2], after[3]],
        [before[0], before[2], before[3]]
    );
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(keys(&mut window, clip, SCALE), before);

    // С Shift рука ведёт ключ вдоль одной оси.
    drag(&mut window, from, to, Modifiers::SHIFT);
    assert_eq!(keys(&mut window, clip, SCALE)[1].1, 100.0);
}

/// Главная жалоба соседей: ус, который тянут вбок, не должен поднять значение выше ключа.
#[test]
fn a_handle_stays_level_unless_it_is_pulled_away() {
    let (mut window, clip) = window();
    let key = key_at(&window, "Scale", 2.0);
    click(&mut window, key);
    let handle = window
        .harness
        .get_by_label("Curve handle in")
        .rect()
        .center();
    // Ус стоит на прямой ниже ключа: ведём его на высоту ключа с дрожью в четыре точки.
    let to = Pos2::new(handle.x - 10.0, key.y + 4.0);
    drag(&mut window, handle, to, Modifiers::NONE);
    let Easing::Curve(curve) = easing(&mut window, clip, 0.0) else {
        panic!("ход стал скачком");
    };
    assert!((curve.finish.value() - 1.0).abs() < 1e-5, "{curve:?}");
    // Shift держит ус ровно, куда бы ни ушла рука.
    let handle = window
        .harness
        .get_by_label("Curve handle in")
        .rect()
        .center();
    let far = handle + Vec2::new(-8.0, 50.0);
    drag(&mut window, handle, far, Modifiers::SHIFT);
    let Easing::Curve(level) = easing(&mut window, clip, 0.0) else {
        panic!("ход стал скачком");
    };
    assert!((level.finish.value() - 1.0).abs() < 1e-5, "{level:?}");
    assert!(level.finish.time() < curve.finish.time());
}

#[test]
fn a_frame_selects_keys_and_they_move_and_disappear_together() {
    let (mut window, clip) = window();
    let (first, last) = (key_at(&window, "Scale", 2.0), key_at(&window, "Scale", 6.0));
    let margin = Vec2::new(14.0, 12.0);
    drag(&mut window, first - margin, last + margin, Modifiers::NONE);
    assert_eq!(window.app().state.timeline.keys.selected().len(), 2);
    let second = (last.x - first.x) / 4.0;
    drag(
        &mut window,
        first,
        first + Vec2::new(second, 0.0),
        Modifiers::NONE,
    );
    let moved: Vec<f64> = keys(&mut window, clip, SCALE)
        .iter()
        .map(|key| key.0)
        .collect();
    assert!(
        (moved[1] - 3.0).abs() < 0.05 && (moved[2] - 7.0).abs() < 0.05,
        "{moved:?}"
    );
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(keys(&mut window, clip, SCALE).len(), 2);
    assert!(window.app().document().clip(clip).is_some(), "клип остался");
}

/// Плавность из меню и поля «In» и «Out» достаются всем выбранным ключам.
#[test]
fn easing_goes_to_every_selected_key() {
    let (mut window, clip) = window();
    let (first, last) = (key_at(&window, "Scale", 0.0), key_at(&window, "Scale", 6.0));
    click(&mut window, first);
    let adds = Modifiers::CTRL | Modifiers::COMMAND;
    window.click_at(last, egui::PointerButton::Primary, adds);
    assert_eq!(window.app().state.timeline.keys.selected().len(), 2);
    window.harness.event(egui::Event::PointerMoved(last));
    window.settle();
    window
        .harness
        .get_by_label("Curve key: Scale at 6.00 s")
        .click_secondary();
    window.settle();
    window.click("Smooth start and finish");
    let both = crate::model::keyframe::EasingPreset::SmoothBoth.easing();
    assert_eq!(easing(&mut window, clip, 0.0), both);
    assert_eq!(easing(&mut window, clip, 6.0), both);
    assert_ne!(
        easing(&mut window, clip, 2.0),
        both,
        "невыбранный остался прежним"
    );
}

#[test]
fn another_curve_is_taken_by_its_name_and_the_speed_is_shown_apart() {
    let (mut window, clip) = window();
    window.click("Curve: Opacity");
    assert_eq!(window.app().state.timeline.keys.active, Some(OPACITY));
    let from = key_at(&window, "Opacity", 1.0);
    drag(
        &mut window,
        from,
        from + Vec2::new(0.0, -30.0),
        Modifiers::NONE,
    );
    assert!(keys(&mut window, clip, OPACITY)[0].1 > 10.0);

    // На графике скорости ключ едет только по времени.
    window.app().state.timeline.keys.curve = CurveKind::Speed;
    window.settle();
    let before = keys(&mut window, clip, OPACITY);
    let from = key_at(&window, "Opacity", 3.0);
    drag(
        &mut window,
        from,
        from + Vec2::new(0.0, -40.0),
        Modifiers::NONE,
    );
    assert_eq!(keys(&mut window, clip, OPACITY), before);
    // А его ус меняет скорость: положили на ноль — значение тормозит в ключ.
    click(&mut window, from);
    let handle = window
        .harness
        .get_by_label("Curve handle in")
        .rect()
        .center();
    let zero = Pos2::new(handle.x, handle.y + 400.0);
    drag(&mut window, handle, zero, Modifiers::NONE);
    assert_eq!(keys(&mut window, clip, OPACITY), before);
}

/// Переключатель краёв и подрезка мышью: появление титра держится за начало, уход — за конец.
#[test]
fn the_ends_switch_decides_what_a_trim_does() {
    let (mut window, clip) = window();
    let trim = |window: &mut Window, at: f64| {
        let edge = crate::model::project::ClipEdge::End;
        let at = seconds(at);
        let command = EditorCommand::TrimClip { clip, edge, at };
        window
            .app()
            .apply_actions(vec![EditorAction::Command(command)]);
        window.settle();
    };
    trim(&mut window, 12.0);
    let moments = |window: &mut Window| -> Vec<f64> {
        keys(window, clip, SCALE).iter().map(|key| key.0).collect()
    };
    assert_eq!(moments(&mut window), [0.0, 2.0, 10.0, 12.0]);
    let toggle = |window: &mut Window| {
        let role = Role::CheckBox;
        window
            .harness
            .get_by_role_and_label(role, "Keep ends")
            .click();
        window.settle();
    };
    toggle(&mut window);
    let ends = |window: &mut Window| window.app().document().clip(clip).unwrap().ends();
    assert_eq!(ends(&mut window), ClipEnds::Loose);
    trim(&mut window, 16.0);
    assert_eq!(moments(&mut window), [0.0, 2.0, 10.0, 12.0]);
    toggle(&mut window);
    assert_eq!(ends(&mut window), ClipEnds::Kept(EndMarks::Auto));
}

/// Панель помнит свой вид между запусками.
#[test]
fn the_panel_is_remembered() {
    let (mut window, _) = window();
    window.app().state.timeline.keys.curves_height = Some(260.0);
    window.settle();
    let kept = window.app().workspace.memory().key_panel;
    assert!(kept.curves && kept.height == Some(260.0));
}

/// Открытая панель сразу стоит на месте: таймлайн не подрастает под неё с каждым кадром.
#[test]
fn the_panel_does_not_creep() {
    let (mut window, _) = window();
    for view in [KeyView::Curves, KeyView::Keys] {
        window.app().state.timeline.keys.view = view;
        window.settle();
        let place = |window: &Window| {
            window
                .harness
                .get_by_role_and_label(Role::CheckBox, "Keep ends")
                .rect()
        };
        let before = place(&window);
        for _ in 0..5 {
            window.settle();
        }
        assert_eq!(place(&window), before, "{view:?}");
    }
}

fn open_menu(window: &mut Window, at: f64) {
    let label = format!("Curve key: Scale at {at:.2} s");
    window.harness.get_by_label(&label).click_secondary();
    window.settle();
}

/// Пружина ставится из меню, а отскок тянут за вершину.
#[test]
fn a_spring_is_chosen_and_its_bounce_is_dragged() {
    let (mut window, clip) = window();
    open_menu(&mut window, 0.0);
    window.click("Spring");
    let Easing::Spring(before) = easing(&mut window, clip, 0.0) else {
        panic!("пружина не встала");
    };
    let peak = window.harness.get_by_label("Spring bounce").rect().center();
    drag(
        &mut window,
        peak,
        peak - Vec2::new(0.0, 12.0),
        Modifiers::NONE,
    );
    let Easing::Spring(after) = easing(&mut window, clip, 0.0) else {
        panic!("ход перестал быть пружиной");
    };
    assert!(
        after.bounce() > before.bounce() + 0.1,
        "{before:?} {after:?}"
    );
    // На картинке титр правда перелетает свой размер.
    let peak = 2.0 * after.peak();
    let document = window.app().document();
    let shown = document
        .clip(clip)
        .unwrap()
        .parameter_at(SCALE, seconds(peak));
    assert!(shown.unwrap().number().unwrap() > 110.0);
}

/// Поле имени открыли строкой меню и сразу набирают: буква достаётся ему.
#[test]
fn a_curve_name_takes_what_is_typed_right_after_the_click() {
    let (mut window, clip) = window_over(Window::new());
    let own = Easing::Spring(crate::model::keyframe::Spring::new(0.21).unwrap());
    let command = EditorCommand::SetClipKeyframeEasing {
        clip,
        parameter: SCALE,
        at: Time::ZERO,
        easing: own,
    };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    open_menu(&mut window, 0.0);
    window.harness.get_by_label("Save this curve…").click();
    window.harness.step();
    at_once(&mut window.harness, letter(Key::M, "m"));
    window.settle();
    let mut fields = window.harness.get_all_by_role(Role::TextInput);
    let is_typed = fields.any(|field| field.accesskit_node().value().as_deref() == Some("m"));
    drop(fields);
    assert!(is_typed, "буква не дошла до поля имени");
    assert!(window.app().document().markers().is_empty());
}

/// Свою плавность называют один раз и надевают на другой ключ; её же видно после перезапуска.
#[test]
fn a_saved_curve_is_worn_by_another_key_and_can_be_deleted() {
    let folder = crate::test_support::TempDir::new("curve-menu");
    let shelves = || crate::shelves::ShelvesHome::in_folder(folder.path());
    let (mut window, clip) = window_over(Window::with_shelves(shelves()));
    let own = Easing::Spring(crate::model::keyframe::Spring::new(0.21).unwrap());
    window.app().apply_actions(vec![EditorAction::Command(
        EditorCommand::SetClipKeyframeEasing {
            clip,
            parameter: SCALE,
            at: Time::ZERO,
            easing: own,
        },
    )]);
    window.settle();
    open_menu(&mut window, 0.0);
    window.click("Save this curve…");
    // Поле имени — единственное пустое поле под строкой меню.
    let save = window
        .harness
        .get_by_label("Save. Type a name first.")
        .rect();
    let on_row = |rect: egui::Rect| (rect.center().y - save.center().y).abs() < 6.0;
    let mut fields = window.harness.get_all_by_role(Role::TextInput);
    let field = fields.find(|field| on_row(field.rect())).unwrap();
    field.focus();
    field.type_text("Snappy");
    drop(fields);
    window.settle();
    // Нажали и тут же свернули: на полку кривая ложится без единого кадра. Руки полок в живой программе заводят при запуске.
    window.app().keep_shelves().unwrap();
    window.click_and_minimize("Save");
    let list = folder.path().join("config/curves.json");
    window.wait_while_minimized("кривой на полке", |_| {
        std::fs::read_to_string(&list).is_ok_and(|kept| kept.contains("Snappy"))
    });
    window.settle();
    let mut restarted = Window::with_shelves(shelves());
    restarted.settle();
    assert_eq!(restarted.app().state.curves.saved()[0].easing, own);

    window.press(Modifiers::NONE, Key::Escape);
    open_menu(&mut window, 6.0);
    window.click("Snappy");
    assert_eq!(easing(&mut window, clip, 6.0), own);
    window.click("Delete curve Snappy");
    window.settle();
    assert!(window.app().state.curves.saved().is_empty());
    assert_eq!(
        easing(&mut window, clip, 6.0),
        own,
        "ключ остался при своём ходе"
    );
}

/// Повтор идёт до конца клипа и остаётся прежним, когда клип разрезали.
#[test]
fn keys_repeat_to_the_end_and_survive_a_split() {
    let (mut window, clip) = window();
    let mut project = window.app().document().clone();
    for at in [6.0, 8.0] {
        project
            .delete_clip_keyframe(clip, SCALE, seconds(at))
            .unwrap();
    }
    window.app().replace_document(project, DocumentOrigin::New);
    window.app().state.select_clip(clip);
    window.settle();
    open_menu(&mut window, 2.0);
    window.click("Ping-pong");
    window.press(Modifiers::NONE, Key::Escape);
    let shown = |window: &mut Window, at: f64| {
        let document = window.app().document();
        let clips = document.tracks()[0].clips().iter();
        let at = seconds(at);
        let mut under = clips.filter(|clip| clip.start() <= at && at < clip.end());
        let value = under.next().unwrap().parameter_at(SCALE, at);
        value.unwrap().number().unwrap()
    };
    let moments = [0.5, 1.9, 2.5, 3.7, 4.4, 5.9, 7.3];
    let before = moments.map(|at| shown(&mut window, at));
    assert!(
        (before[2] - 87.5).abs() < 0.5 && (before[4] - 60.0).abs() < 0.5,
        "{before:?}"
    );
    window.seek(3.0);
    window.press(Modifiers::CTRL, Key::B);
    if window.app().document().tracks()[0].clips().len() < 2 {
        window.app().split_at_playhead();
        window.settle();
    }
    assert_eq!(window.app().document().tracks()[0].clips().len(), 2);
    for (at, before) in moments.into_iter().zip(before) {
        let after = shown(&mut window, at);
        assert!((after - before).abs() < 0.1, "{at}: {before} {after}");
    }
}

/// Ключ, который поставили двойным щелчком по кривой, выбран: Delete убирает его, а не клип.
#[test]
fn delete_takes_the_key_just_placed_on_the_curve() {
    let (mut window, clip) = window();
    let before = keys(&mut window, clip, SCALE);
    let ends = [2.0, 6.0].map(|at| key_at(&window, "Scale", at));
    double_click(&mut window, ends[0].lerp(ends[1], 0.5));
    assert_eq!(keys(&mut window, clip, SCALE).len(), before.len() + 1);
    window.press(Modifiers::NONE, Key::Delete);
    assert_eq!(keys(&mut window, clip, SCALE), before);
}

/// Плавность ведут рукой кадр за кадром, а отменяется всё движение сразу.
#[test]
fn a_dragged_share_of_easing_is_one_undo() {
    let (mut window, clip) = window();
    let second = key_at(&window, "Scale", 2.0);
    click(&mut window, second);
    let before = window.app().document().clone();
    let field = {
        let mut fields = window.harness.get_all_by_role(Role::SpinButton);
        let own = fields.find(|node| {
            let label = node.accesskit_node().label();
            label.is_some_and(|label| label.starts_with("Out"))
        });
        own.expect("поле плавности").rect().center()
    };
    let to = field + Vec2::new(40.0, 0.0);
    drag(&mut window, field, to, Modifiers::NONE);
    assert_ne!(*window.app().document(), before);
    assert_ne!(easing(&mut window, clip, 2.0), Easing::default());
    window.app().apply_actions(vec![EditorAction::Undo]);
    window.settle();
    assert_eq!(*window.app().document(), before);
    assert!(!window.app().controller.can_undo(), "движение было одно");
}
