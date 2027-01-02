#![allow(clippy::unwrap_used)]
//! Правка вырезанного предмета руками в настоящем окне: от мазка мышью до документа.
use super::*;
use crate::{
    app::{
        cutout_desk::tests::{all_needs, cutting, finishes, makes},
        editing_tests::{PRIMARY, Window},
        object_desk::tests::{
            click, hover, is_shown, middle, objects, press, ready, start_picking, wait,
        },
    },
    engine::mask_making::fake::MakingProgress,
    model::mask::{FixAction, FixFigure},
};
use egui::{Event, Key, Modifiers, MouseWheelUnit, Pos2, TouchPhase, Vec2};
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    cutouts::SeenShape,
    time::{MediaRange, MediaTime},
    timeline::{CutoutNeed, Start},
};

/// Предмет вырезан, плеер стоит на его кадре. Предмет — квадрат посередине кадра.
fn cut_out() -> (Window, ClipId) {
    let (mut window, clip) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    show_square(&mut window);
    (window, clip)
}

/// Кадр под плеером посчитан.
fn show_square(window: &mut Window) {
    let at = window.app().shown_moment();
    let clip = window.app().state.selection().clips()[0];
    let document = window.app().controller.known();
    let spot = document.own_picture(clip, at, document.knowledge());
    let spot = spot.unwrap();
    let start = to_media_time(spot.moment);
    let end = MediaTime::from_ticks(start.ticks() + 1_000_000);
    let side = 64;
    let is_own = |cell: u32| {
        [cell % side, cell / side]
            .iter()
            .all(|at| (24..40).contains(at))
    };
    let shares = (0..side * side).map(|cell| if is_own(cell) { 255 } else { 0 });
    let mut state = window.app().fake_masks.state();
    state.seen = Some(SeenShape {
        seen: MediaRange::new(start, end),
        side,
        shares: shares.collect(),
    });
    drop(state);
    grows(window);
}

/// Кадров на диске прибавилось, и окно это увидело.
fn grows(window: &mut Window) {
    let masks = window.app().engine_ports.objects().masks();
    masks.cutouts.has_grown();
    wait(window);
}

fn take(window: &mut Window, label: &str) {
    // Так же подписаны и другие ручки: нужна кнопка переключателя, она в ряду с «Off».
    let row = window
        .harness
        .get_all_by_label("Outline")
        .next()
        .unwrap()
        .rect()
        .center()
        .y;
    let button = window
        .harness
        .get_all_by_label(label)
        .min_by(|a, b| {
            let away = |rect: egui::Rect| (rect.center().y - row).abs();
            away(a.rect()).total_cmp(&away(b.rect()))
        })
        .unwrap();
    button.click();
    window.settle();
}

fn drag(window: &mut Window, from: Pos2, to: Pos2, modifiers: Modifiers) {
    drag_and_minimize(window, from, to, modifiers);
    wait(window);
}

/// То же перетаскивание, но последний его кадр — тот, где отпустили кнопку.
fn drag_and_minimize(window: &mut Window, from: Pos2, to: Pos2, modifiers: Modifiers) {
    hover(window, from);
    window.harness.event(Event::ModifiersChanged(modifiers));
    press(window, from, true, modifiers);
    for step in 1..=4 {
        let at = from + (to - from) * (step as f32 / 4.0);
        window.harness.event(Event::PointerMoved(at));
        window.harness.step();
    }
    // Клавишу отпускают вместе с кнопкой, в одном кадре окна.
    let release = Event::PointerButton {
        pos: to,
        button: PRIMARY,
        pressed: false,
        modifiers,
    };
    let input = window.harness.input_mut();
    input
        .events
        .extend([release, Event::ModifiersChanged(Modifiers::NONE)]);
    window.harness.step();
}

/// Ширину кисти поменяли колесом и тут же свернули окно: она уже в настройках.
#[test]
fn a_brush_width_turned_by_the_last_frame_is_kept() {
    let (mut window, _) = cut_out();
    take(&mut window, "Remove");
    let at = middle(&window);
    hover(&mut window, at);
    let brush = |window: &mut Window| window.app().workspace.home().now().object_masks.brush();
    let before = brush(&mut window);
    window.harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: Vec2::new(0.0, 1.0),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
    });
    window.harness.step();
    assert!(brush(&mut window) > before);
}

/// Мазок отпустили и тут же свернули окно: правка маски уже в документе.
#[test]
fn a_stroke_ended_by_the_last_frame_is_kept() {
    let (mut window, clip) = cut_out();
    take(&mut window, "Remove");
    let at = middle(&window);
    let to = at + Vec2::new(60.0, 0.0);
    drag_and_minimize(&mut window, at, to, Modifiers::NONE);
    assert_eq!(objects(&window, clip)[0].fixes.len(), 1);
}

#[test]
fn strokes_become_one_fix_of_the_frame_and_undo_takes_them_back() {
    let (mut window, clip) = cut_out();
    take(&mut window, "Remove");
    let at = middle(&window);
    drag(&mut window, at, at + Vec2::new(60.0, 0.0), Modifiers::NONE);
    let object = objects(&window, clip).remove(0);
    assert_eq!(object.fixes.len(), 1);
    // Предмет показали на этом же кадре: правка встаёт на его место.
    assert_eq!(object.fixes[0].at, object.shown_at);
    let stroke = &object.fixes[0].strokes[0];
    assert_eq!(stroke.action, FixAction::Remove);
    assert_eq!(stroke.figure, FixFigure::Brush { reach: 0.03 });
    assert!(stroke.points.len() > 2);
    assert!(stroke.points.iter().all(|at| (at[1] - 0.5).abs() < 0.02));
    // Мазок виден, пока маска не пересчиталась.
    assert_eq!(window.app().state.mask_tool.fixing.pending.len(), 1);
    // Считать велено правку, а не прежний показ, и она первая.
    let is_fixed = |need: &CutoutNeed| matches!(need.cutout.start, Start::Fixed(_));
    assert!(is_fixed(&cutting(&mut window).unwrap().0));
    let needs = all_needs(&mut window);
    assert_eq!(needs.len(), 1);
    assert!(is_fixed(&needs[0]));

    take(&mut window, "Add");
    click(&mut window, at + Vec2::new(0.0, 40.0), Modifiers::NONE);
    let object = objects(&window, clip).remove(0);
    let actions = object.fixes[0].strokes.iter().map(|stroke| stroke.action);
    assert_eq!(
        actions.collect::<Vec<_>>(),
        [FixAction::Remove, FixAction::Add]
    );
    window.press(Modifiers::CTRL, Key::Z);
    window.press(Modifiers::CTRL, Key::Z);
    assert!(objects(&window, clip)[0].fixes.is_empty());

    window.app().fake_masks.state().is_frame_ready = true;
    grows(&mut window);
    assert!(window.app().state.mask_tool.fixing.pending.is_empty());
}

#[test]
fn the_edge_is_dragged_and_alt_keeps_it_exactly_there() {
    let (mut window, clip) = cut_out();
    let middle = middle(&window);
    // Сколько точек экрана занимает картинка, видно по мазку известной длины.
    take(&mut window, "Add");
    drag(
        &mut window,
        middle,
        middle + Vec2::new(60.0, 0.0),
        Modifiers::NONE,
    );
    let points = objects(&window, clip)[0].fixes[0].strokes[0].points.clone();
    let width = 60.0 / (points[points.len() - 1][0] - points[0][0]);
    window.press(Modifiers::CTRL, Key::Z);
    take(&mut window, "Outline");
    assert!(!window.app().state.mask_tool.fixing.scene.outline.is_empty());
    // Правый край квадрата: 40-я клетка из 64.
    let edge = middle + Vec2::new(width * (40.0 / 64.0 - 0.5), 0.0);
    let hits = |window: &Window| {
        let object = objects(window, clip).remove(0);
        object
            .fixes
            .first()
            .map_or(Vec::new(), |fix| fix.strokes.clone())
    };
    drag(
        &mut window,
        middle,
        middle + Vec2::new(9.0, 0.0),
        Modifiers::NONE,
    );
    assert_eq!(hits(&window), vec![], "посреди предмета браться не за что");
    drag(
        &mut window,
        edge,
        edge + Vec2::new(40.0, 0.0),
        Modifiers::NONE,
    );
    let strokes = hits(&window);
    assert_eq!(strokes.len(), 1);
    assert_eq!(strokes[0].action, FixAction::Add);
    assert_eq!(strokes[0].figure, FixFigure::Pulled { snap: 0.02 });
    drag(
        &mut window,
        edge,
        edge - Vec2::new(40.0, 0.0),
        Modifiers::ALT,
    );
    let strokes = hits(&window);
    assert_eq!(strokes[1].action, FixAction::Remove);
    assert_eq!(strokes[1].figure, FixFigure::Pulled { snap: 0.0 });
}

#[test]
fn the_wheel_changes_the_brush_and_the_program_remembers_it() {
    let (mut window, _) = cut_out();
    take(&mut window, "Hair");
    let at = middle(&window);
    hover(&mut window, at);
    let brush = |window: &mut Window| window.app().workspace.settings().object_masks.brush();
    let before = brush(&mut window);
    window.harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: Vec2::new(0.0, 2.0),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
    });
    wait(&mut window);
    let after = brush(&mut window);
    assert!((after / before - 1.2544).abs() < 0.01, "{before} и {after}");
    let reach = window.app().state.mask_tool.fixing.scene.reach;
    assert!((reach - after / 200.0).abs() < 1e-6);
}

/// Кисти стоят на месте, пока маска считается: иначе следующий щелчок попал бы мимо.
#[test]
fn tools_stay_in_place_and_leave_the_edge_alone() {
    let (mut window, clip) = cut_out();
    let place = |window: &Window| {
        let outline = window.harness.get_all_by_label("Outline").next();
        outline.unwrap().rect()
    };
    let edge = objects(&window, clip)[0].edge;
    take(&mut window, "Hair");
    assert_eq!(
        window.app().state.mask_tool.fixing.tool(),
        Some(FixTool::Hair)
    );
    // Рядом есть край с той же подписью.
    assert_eq!(objects(&window, clip)[0].edge, edge);
    makes(
        &mut window,
        MakingProgress::Working(0.4),
        "Cutting out… 40%",
    );
    wait(&mut window);
    let counting = place(&window);
    finishes(&mut window);
    wait(&mut window);
    assert_eq!(counting, place(&window));
}

#[test]
fn a_frame_that_is_not_ready_refuses_strokes() {
    let (mut window, clip) = cut_out();
    window.seek(5.0);
    take(&mut window, "Add");
    let at = middle(&window);
    drag(&mut window, at, at + Vec2::new(60.0, 0.0), Modifiers::NONE);
    assert!(objects(&window, clip)[0].fixes.is_empty());
    // Escape сначала кладёт инструмент, и только потом закрывает маску.
    window.press(Modifiers::NONE, Key::Escape);
    assert_eq!(window.app().state.mask_tool.fixing.tool(), None);
    assert!(window.app().state.mask_tool.edited().is_some());
    window.press(Modifiers::NONE, Key::Escape);
    assert!(!window.app().state.mask_tool.is_open());
}

#[test]
fn fixed_frames_are_found_and_taken_back() {
    let (mut window, clip) = cut_out();
    take(&mut window, "Add");
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    window.seek(5.0);
    show_square(&mut window);
    click(&mut window, at, Modifiers::NONE);
    let fixes = objects(&window, clip)[0].fixes.len();
    assert_eq!(fixes, 2);
    assert!(is_shown(&window, "Fix 2 of 2"));
    // Два показа делят клип: у каждого своя часть.
    assert_eq!(all_needs(&mut window).len(), 2);
    window.click("Previous");
    let there = window.app().state.player.playhead().as_secs_f64();
    assert!((there - 4.0).abs() < 0.04, "{there}");
    show_square(&mut window);
    assert!(is_shown(&window, "Fix 1 of 2"));
    window.click("Undo fix");
    let object = objects(&window, clip).remove(0);
    assert_eq!(object.fixes.len(), 1);
    assert_ne!(object.fixes[0].at, object.shown_at);
    assert!(is_shown(&window, "1 fixed frame"));
}

/// Одна кнопка — одна запись истории: титр выделен, а предмет остаётся перед буквами.
#[test]
fn a_title_goes_behind_the_object_with_one_button() {
    let (mut window, clip) = cut_out();
    let count = |window: &mut Window| window.app().document().tracks().len();
    let before = count(&mut window);
    window.click("Put a title behind");
    window.settle();
    assert_eq!(count(&mut window), before + 2);
    let title = window.app().state.selection().clips().to_vec();
    assert_eq!(title.len(), 1);
    let content = window
        .app()
        .document()
        .clip(title[0])
        .unwrap()
        .content()
        .clone();
    assert!(matches!(
        content,
        crate::model::project::ClipContent::Text { .. }
    ));
    assert!(objects(&window, clip).is_empty(), "сам клип стал фоном");
    // Маска переехала на копию, и посчитанное на диске ей подходит: заказ тот же.
    assert_eq!(all_needs(&mut window).len(), 1);
    window.press(Modifiers::CTRL, Key::Z);
    window.settle();
    assert_eq!(count(&mut window), before);
    assert_eq!(objects(&window, clip).len(), 1);
}
