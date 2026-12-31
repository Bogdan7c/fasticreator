#![allow(clippy::unwrap_used)]
//! Предмет под рукой в настоящем окне: подсветка, щелчок, рамка, поправки и ход счёта.
use super::{
    super::{
        editing_tests::{PRIMARY, Window},
        tracking_desk::tests::opened,
    },
    *,
};
use crate::{
    export::{ExportAudio, ExportFormat, ExportQuality, ExportRequest, RunEvent},
    library::CardKey,
    model::{
        mask::{ClueSide, MaskOperation, MaskParameter},
        time::TimeRange,
    },
    state::last_choice::LastChoice,
    test_support::TempDir,
    workspace::CutoutOrder,
};
use egui::{Event, Key, Modifiers, MouseWheelUnit, Pos2, TouchPhase, Vec2};
use egui_kittest::kittest::{By, Queryable as _};
use media_engine::{cutouts::MakingOrder, timeline::Start};
use model_store::Presence;

const MODELS: [&str; 2] = ["edgetam", "vitmatte-small-composition-1k"];

/// Видеоклип выделен, сети на диске, под любой точкой — вещь и её часть.
pub(in crate::app) fn ready() -> (Window, ClipId) {
    let (mut window, clip) = opened();
    for model in MODELS {
        window.app().puts_model(model, Presence::Ready);
    }
    window.app().fake_objects.will_find(&[0.2, 0.6], 1);
    // Не первый кадр: так видно, что маска берётся с того места, где стоит плеер.
    window.seek(4.0);
    (window, clip)
}

pub(in crate::app) fn wait(window: &mut Window) {
    // Плеер должен постоять на кадре, иначе разглядывать его рано.
    for _ in 0..40 {
        window.harness.step();
    }
}

pub(in crate::app) fn is_shown(window: &Window, text: &str) -> bool {
    let text = By::new().label_contains(text);
    window.harness.query(text).is_some()
}

pub(in crate::app) fn start_picking(window: &mut Window) {
    window.click("Add mask");
    // Такое же слово есть у стабилизации: нужна строка меню, она рядом с прямоугольником.
    let neighbour = window.harness.get_by_label("Rectangle").rect().center();
    let rows = window.harness.get_all_by_label("Object");
    let row = rows.min_by(|a, b| {
        let away = |rect: egui::Rect| rect.center().distance(neighbour);
        away(a.rect()).total_cmp(&away(b.rect()))
    });
    row.unwrap().click();
    window.settle();
}

pub(in crate::app) fn middle(window: &Window) -> Pos2 {
    window
        .harness
        .get_by_label("Mask on the frame")
        .rect()
        .center()
}

pub(in crate::app) fn hover(window: &mut Window, at: Pos2) {
    window.harness.event(Event::PointerMoved(at));
    wait(window);
}

pub(in crate::app) fn press(window: &mut Window, pos: Pos2, pressed: bool, modifiers: Modifiers) {
    window.harness.event(Event::PointerButton {
        pos,
        button: PRIMARY,
        pressed,
        modifiers,
    });
    window.harness.step();
}

pub(in crate::app) fn click(window: &mut Window, at: Pos2, modifiers: Modifiers) {
    window.harness.event(Event::ModifiersChanged(modifiers));
    window.harness.event(Event::PointerMoved(at));
    window.harness.step();
    press(window, at, true, modifiers);
    press(window, at, false, modifiers);
    window
        .harness
        .event(Event::ModifiersChanged(Modifiers::NONE));
    wait(window);
}

pub(in crate::app) fn objects(window: &Window, clip: ClipId) -> Vec<MaskObject> {
    let document = window.harness.state().controller.document();
    let masks = document.clip(clip).unwrap().masks().masks().iter();
    masks.filter_map(|mask| mask.object().cloned()).collect()
}

#[test]
fn a_click_cuts_the_object_out_of_the_whole_clip() {
    let (mut window, clip) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    hover(&mut window, at);
    let lit = window
        .app()
        .state
        .mask_tool
        .search
        .current()
        .cloned()
        .unwrap();
    assert_eq!(lit.reading, Some(2), "подсвечена вещь целиком");
    assert!(!lit.outline.is_empty() && !lit.filling.is_empty());
    click(&mut window, at, Modifiers::NONE);
    let object = objects(&window, clip).remove(0);
    assert_eq!((object.reading, object.clues.len()), (Some(2), 1));
    let place = object.clues[0].at;
    assert!(
        place.iter().all(|side| (side - 0.5).abs() < 0.02),
        "{place:?}"
    );
    // Маска открыта, а счёт уже идёт, и на весь клип.
    assert!(window.app().state.mask_tool.edited().is_some());
    let need = {
        let state = window.app().fake_cutouts.state();
        assert_eq!((state.wanted.len(), state.order), (1, MakingOrder::Whole));
        state.wanted[0].clone()
    };
    let length = window.harness.state().controller.document();
    let length = length.clip(clip).unwrap().duration();
    assert!(need.span.duration().ticks() >= length.ticks());
    assert!(is_shown(&window, "Cutting out… 0%"));
    window.app().fake_cutouts.state().progress = Some(CutoutProgress::Working(0.426));
    window.settle();
    assert!(is_shown(&window, "Cutting out… 42%"));
    window.app().fake_cutouts.state().progress = Some(CutoutProgress::Ready);
    window.settle();
    assert!(!is_shown(&window, "Cutting out"));
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(objects(&window, clip), vec![]);
    window.settle();
    assert_eq!(
        window.app().fake_cutouts.state().wanted,
        vec![],
        "отменённое не считают"
    );
}

#[test]
fn the_wheel_picks_a_part_and_a_drag_draws_a_box() {
    let (mut window, clip) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    hover(&mut window, at);
    window.harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: Vec2::new(0.0, -1.0),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
    });
    window.harness.step();
    click(&mut window, at, Modifiers::NONE);
    assert_eq!(objects(&window, clip)[0].reading, Some(1));

    start_picking(&mut window);
    let corner = at - Vec2::new(60.0, 40.0);
    window.harness.event(Event::PointerMoved(corner));
    window.harness.step();
    press(&mut window, corner, true, Modifiers::NONE);
    window
        .harness
        .event(Event::PointerMoved(at + Vec2::new(60.0, 40.0)));
    window.harness.step();
    press(
        &mut window,
        at + Vec2::new(60.0, 40.0),
        false,
        Modifiers::NONE,
    );
    wait(&mut window);
    let boxed = objects(&window, clip).remove(1);
    let [left, top, right, bottom] = boxed.frame.unwrap();
    assert!(left < 0.5 && top < 0.5 && right > 0.5 && bottom > 0.5);
    assert!(boxed.clues.is_empty());
}

#[test]
fn shift_adds_alt_removes_and_another_frame_refuses() {
    let (mut window, clip) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    let sides = |window: &Window| -> Vec<ClueSide> {
        let object = objects(window, clip).remove(0);
        object.clues.iter().map(|clue| clue.side).collect()
    };
    click(&mut window, at + Vec2::new(30.0, 0.0), Modifiers::SHIFT);
    assert_eq!(sides(&window), [ClueSide::Object; 2]);
    click(&mut window, at - Vec2::new(30.0, 0.0), Modifiers::ALT);
    assert_eq!(sides(&window)[2], ClueSide::Extra);
    let reading = objects(&window, clip)[0].reading;
    assert_eq!(reading, Some(2), "поправка продолжает выбранный предмет");
    // Простой щелчок по готовой маске ничего не меняет.
    click(&mut window, at + Vec2::new(0.0, 30.0), Modifiers::NONE);
    assert_eq!(sides(&window).len(), 3);
    window.seek(4.5);
    wait(&mut window);
    click(&mut window, at + Vec2::new(30.0, 10.0), Modifiers::SHIFT);
    assert_eq!(
        sides(&window).len(),
        3,
        "точка с другого кадра легла бы не туда"
    );
}

#[test]
fn nothing_under_the_hand_adds_nothing() {
    let (mut window, clip) = ready();
    window.app().fake_objects.will_find(&[], 0);
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    assert_eq!(objects(&window, clip), vec![]);
    assert!(
        window.app().state.mask_tool.showing().is_some(),
        "можно попробовать ещё"
    );
    window.press(Modifiers::NONE, Key::Escape);
    wait(&mut window);
    assert!(!window.app().state.mask_tool.is_open());
    assert_eq!(
        window.app().fake_objects.state().order,
        None,
        "память кадра свободна"
    );
}

#[test]
fn another_edge_asks_for_another_mask_of_the_same_object() {
    let (mut window, clip) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    let before = window.app().fake_cutouts.state().wanted[0].cutout.clone();
    // Кисть с такой же подписью стоит ниже.
    window
        .harness
        .get_all_by_label("Hair")
        .next()
        .unwrap()
        .click();
    window.settle();
    window.settle();
    assert_eq!(objects(&window, clip)[0].edge, ObjectEdge::Hair);
    let after = window.app().fake_cutouts.state().wanted[0].cutout.clone();
    assert_eq!((&after.start, after.at), (&before.start, before.at));
    assert_ne!(after.edge, before.edge);
    window.app().fake_cutouts.state().progress = Some(CutoutProgress::Failed(
        media_engine::error::EngineError::NothingToTrack,
    ));
    window.settle();
    assert!(is_shown(&window, "The object was not found"));
    window.click("Try again");
    window.settle();
    assert_eq!(window.app().fake_cutouts.state().retried, 1);
}

#[test]
fn without_networks_the_window_offers_them_and_downloads_nothing_itself() {
    let (mut window, clip) = opened();
    start_picking(&mut window);
    assert!(is_shown(&window, "Object masks cut people and things"));
    assert!(window.app().fake_models.started().is_empty());
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    assert_eq!(objects(&window, clip), vec![]);
    assert!(window.app().fake_cutouts.state().wanted.is_empty());
}

#[test]
fn the_settings_decide_when_and_how_the_work_goes() {
    let (mut window, _) = ready();
    let settings = ObjectMaskSettings {
        start_at_once: false,
        order: CutoutOrder::ShapeFirst,
        edge_size: 720,
        ..ObjectMaskSettings::default()
    };
    window
        .app()
        .change_settings(|own| own.object_masks = settings);
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    assert!(window.app().fake_cutouts.state().wanted.is_empty());
    window.click("Cut out");
    window.settle();
    let detail = {
        let state = window.app().fake_cutouts.state();
        assert_eq!(state.order, MakingOrder::RoughFirst);
        state.wanted[0].cutout.edge.as_ref().unwrap().detail
    };
    assert_eq!(detail, 720);
    // Другая подробность — другая маска.
    window
        .app()
        .change_settings(|own| own.object_masks.edge_size = 1440);
    window.settle();
    let state = window.app().fake_cutouts.state();
    assert_eq!(state.wanted[0].cutout.edge.as_ref().unwrap().detail, 1440);
}

/// Писать в плёнку может кто-то один: пока идёт экспорт, это его помощник.
#[test]
fn an_export_gets_the_same_recipe_and_the_films_to_itself() {
    let (mut window, clip) = ready();
    window.app().gets_ready_to_export();
    window.app().state.select_clip(clip);
    window.seek(4.0);
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    let wanted = window.app().fake_cutouts.state().wanted.clone();
    assert_eq!(wanted.len(), 1);
    let document = window.app().document().clone();
    let folder = TempDir::new("object-export");
    let request = ExportRequest {
        spare: Default::default(),
        frame: None,
        row: None,
        output: folder.path().join("film.mp4"),
        publishing: Default::default(),
        range: TimeRange::new(Time::ZERO, document.content_duration()).unwrap(),
        frame_size: document.settings().frame_size(),
        frame_rate: document.settings().frame_rate(),
        format: ExportFormat::ALL[0],
        quality: ExportQuality::Standard,
        audio: ExportAudio::Muted,
    };
    window.app().start_export(vec![request]);
    window.app().waits_for_exports();
    window.settle();
    assert!(window.app().fake_cutouts.state().wanted.is_empty());
    assert!(is_shown(&window, "Continues after the export"));
    let recipe = {
        let script = window.app().fake_exports.script();
        script.started[0].recipe().clone()
    };
    let edge = wanted[0].cutout.edge.as_ref().unwrap();
    assert_eq!(
        (&recipe.follower, &recipe.edge),
        (&wanted[0].cutout.follower, &edge.model)
    );
    assert_eq!(recipe.detail, edge.detail);
    window.app().fake_exports.send(RunEvent::Finished);
    window.app().waits_for_exports();
    window.settle();
    assert!(!is_shown(&window, "Continues after the export"));
    assert_eq!(
        window.app().fake_cutouts.state().wanted,
        wanted,
        "окно досчитывает своё"
    );
}

/// Быстрая рука успевает нажать и отпустить между двумя кадрами окна.
#[test]
fn a_click_within_one_frame_is_not_lost() {
    let (mut window, clip) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    let quick = |window: &mut Window, at: Pos2, modifiers: Modifiers| {
        window.harness.event(Event::PointerMoved(at));
        window.harness.step();
        // Обычный шаг теста раздаёт события по кадрам, а здесь они приходят разом.
        let events = &mut window.harness.input_mut().events;
        events.push(Event::ModifiersChanged(modifiers));
        events.extend([true, false].map(|pressed| Event::PointerButton {
            pos: at,
            button: PRIMARY,
            pressed,
            modifiers,
        }));
        events.push(Event::ModifiersChanged(Modifiers::NONE));
        window.harness.step();
        wait(window);
    };
    quick(&mut window, at, Modifiers::NONE);
    assert_eq!(objects(&window, clip).len(), 1);
    quick(&mut window, at + Vec2::new(30.0, 0.0), Modifiers::SHIFT);
    assert_eq!(objects(&window, clip)[0].clues.len(), 2);
}

/// Выбирать и поправлять можно только то, что видно.
#[test]
fn what_the_mask_hides_is_seen_while_picking() {
    let (mut window, clip) = ready();
    start_picking(&mut window);
    assert_eq!(window.app().picture_for_objects(), None, "масок ещё нет");
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    assert_eq!(
        window.app().picture_for_objects(),
        None,
        "виден готовый вид"
    );
    let wanted = window.app().fake_cutouts.state().wanted.clone();
    window
        .harness
        .event(Event::ModifiersChanged(Modifiers::SHIFT));
    window
        .harness
        .event(Event::PointerMoved(at + Vec2::splat(9.0)));
    wait(&mut window);
    let share = window.app().config.layout.hidden_by_mask_share;
    let revealed = LivePreview::Revealed { clip, share };
    assert_eq!(window.app().picture_for_objects(), Some(revealed.clone()));
    // Маски остаются как были, а последней ложится вся картинка: предмет от неё бледнее не становится.
    let before = window.app().document().clip(clip).unwrap().masks().clone();
    let controller = &window.app().controller;
    let shown = revealed.applied_to(
        controller.stored_document(),
        controller.place(),
        controller.knowledge(),
    );
    let masks = shown.clip(clip).unwrap().masks().masks();
    let (whole, own) = masks.split_last().unwrap();
    assert_eq!(own, before.masks());
    let value = |parameter| whole.values().get(parameter);
    assert!((value(MaskParameter::Opacity) - 100.0 * share).abs() < 1e-3);
    assert!(value(MaskParameter::Width) > 10_000.0 && value(MaskParameter::Height) > 10_000.0);
    assert_eq!(whole.settings().operation, MaskOperation::Add);
    window
        .harness
        .event(Event::ModifiersChanged(Modifiers::NONE));
    wait(&mut window);
    start_picking(&mut window);
    let whole = LivePreview::ForTracking {
        unmasked: vec![clip],
        hidden: None,
    };
    assert_eq!(window.app().picture_for_objects(), Some(whole));
    // Показ целиком — на минуту, и начатый счёт из-за него не бросают.
    assert_eq!(window.app().fake_cutouts.state().wanted, wanted);
}

/// Ручки края стоят у вырезанного предмета. У маски эффекта чистить цвет не от чего, и ползунка там нет.
#[test]
fn edge_sliders_are_shown_where_they_work() {
    let (mut window, clip) = ready();
    start_picking(&mut window);
    let at = middle(&window);
    click(&mut window, at, Modifiers::NONE);
    window.settle();
    for label in ["Calm edge", "Clean color"] {
        // Так подписаны и ползунок, и поле с числом.
        let rows = window.harness.query_all(By::new().label_contains(label));
        assert!(rows.count() > 0, "{label}");
    }
    // Подсказка появляется над самим названием ручки.
    let name = window.harness.get_all_by_label("Calm edge");
    let name = name
        .map(|node| node.rect())
        .min_by(|a, b| a.left().total_cmp(&b.left()));
    hover(&mut window, name.unwrap().center());
    assert!(is_shown(&window, "Removes flicker of the edge"));
    let mask = window.app().document().clip(clip).unwrap().masks().masks()[0].clone();
    for parameter in [MaskParameter::CalmEdge, MaskParameter::CleanColor] {
        assert_eq!(mask.values().get(parameter), 100.0);
        assert!(parameter.works_for(MaskOwner::Clip));
    }
    let effect = MaskOwner::Effect(crate::model::ids::EffectId::from_value(1));
    assert!(MaskParameter::CalmEdge.works_for(effect));
    assert!(!MaskParameter::CleanColor.works_for(effect));
}

/// Первой считается маска, с которой человек работает.
#[test]
fn the_mask_in_hand_goes_first() {
    let (mut window, clip) = ready();
    for shift in [0.0, 40.0] {
        start_picking(&mut window);
        let at = middle(&window) + Vec2::new(shift, 0.0);
        click(&mut window, at, Modifiers::NONE);
    }
    let known = objects(&window, clip);
    let first = |window: &mut Window| {
        let wanted = window.app().fake_cutouts.state().wanted.clone();
        assert_eq!(wanted.len(), 2);
        let Start::Hint(hint) = wanted[0].cutout.start else {
            panic!("это не показ предмета");
        };
        hint
    };
    assert_eq!(Some(first(&mut window)), hint_of(&known[1]));
    let mask = window.app().document().clip(clip).unwrap().masks().masks()[0].id();
    window.app().state.edit_mask(mask);
    window.settle();
    assert_eq!(Some(first(&mut window)), hint_of(&known[0]));
}

/// Щёлкнули по предмету или обвели его и, пока его разглядывали, выбрали карточку. Предмет вырезан, а Delete по-прежнему о карточке.
#[test]
fn an_object_found_late_does_not_take_the_choice_away() {
    let sides = [Vec2::ZERO, Vec2::new(60.0, 40.0)];
    for (side, chooses) in sides
        .into_iter()
        .flat_map(|side| [(side, false), (side, true)])
    {
        let (mut window, clip) = ready();
        start_picking(&mut window);
        let at = middle(&window);
        // Ответа ждут, пока плеер не постоит на кадре.
        for (corner, pressed) in [(at - side, true), (at + side, false)] {
            window.harness.event(Event::PointerMoved(corner));
            window.harness.step();
            press(&mut window, corner, pressed, Modifiers::NONE);
        }
        assert_eq!(objects(&window, clip), vec![], "ответ пришёл сразу");
        let source = window.app().document().media_sources()[0].id();
        let card = CardKey::Source(source);
        if chooses {
            window.app().state.choose_card(card);
        }
        wait(&mut window);
        let found = objects(&window, clip);
        assert_eq!(found.len(), 1, "предмет не вырезан");
        assert_eq!(found[0].frame.is_some(), side != Vec2::ZERO);
        let last = window.app().state.last_choice();
        if chooses {
            assert_eq!(last, LastChoice::Card(card));
        } else {
            assert!(matches!(last, LastChoice::Mask(_)), "{last:?}");
        }
    }
}
