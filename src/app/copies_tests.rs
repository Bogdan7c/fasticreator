//! Копии глазами человека: кнопка, ручки, кадр, рамка, ключи и отмена.
use super::{
    editing_tests::{Window, seconds},
    mask_tests::drag,
    matte_tests::{color_at, color_at_moment},
};
use crate::test_support::DirectEdits;
use crate::{
    editor::{CopiesEdit, EditorAction, EditorCommand},
    engine::visible_area,
    library::LibraryTab,
    model::{
        copies::{Copies, CopiesKnob},
        ids::ClipId,
        keyframe::KeyframeParameter,
        mask::MaskVector,
        motion::MotionPlace,
        project::Clip,
        shape::ShapeKind,
        time::Time,
    },
};
use egui::{Key, Modifiers, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use property::{Id, KnobValue};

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
    let document = &window.harness.state().controller.known();
    let area = visible_area(document, clip(window, id), Time::ZERO, document.knowledge()).unwrap();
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
        window.harness.state().controller.knowledge(),
    );
    // Почти у самого угла прямой фигуры: у повёрнутой на 45° там уже пусто.
    let corner = area.unwrap().size.times(0.46);
    let bare = [0, 0, 0];
    let mut seen = |index| color_at(&mut window, middle(index).plus(corner));
    assert_ne!(seen(0.0), bare, "первая стоит прямо");
    assert_eq!(seen(1.0), bare, "вторая повёрнута");
}

/// «Along a shape»: ближайшая фигура нашлась сама и той же правкой, копии стоят на её краю, где бы ни был сам
/// клип. Разрез фигуры ничего не меняет, а без неё клип снова стоит один на своём месте.
#[test]
fn copies_follow_another_shape() {
    let (mut window, plate) = with_rectangle();
    window.app().create_shape(ShapeKind::Star);
    window.settle();
    let star = window.harness.state().state.selection().clips()[0];
    press(&mut window, "Add copies");
    let arrange = |window: &mut Window, name: &str| {
        {
            let mut lists = window.harness.get_all_by_role(Role::ComboBox);
            let arrange = lists.find(|list| list.value().as_deref() == Some("Grid"));
            arrange.unwrap().click();
        }
        window.settle();
        press(window, name);
    };
    arrange(&mut window, "Along a shape");
    assert_eq!(copies(&window, star).guide(), [plate]);
    // Стену берут за середину: знак точки вращения там не стоит.
    let pivot = window.harness.query_by_label("Pivot on the picture");
    assert!(pivot.is_none());
    let places = |window: &Window| {
        let document = &window.harness.state().controller.known();
        let points = crate::engine::drawn_points(
            document,
            clip(window, star),
            Time::ZERO,
            document.knowledge(),
        );
        points.iter().map(|point| point.x.abs()).fold(0.0, f32::max)
    };
    let edge = {
        let document = &window.harness.state().controller.known();
        let area = visible_area(
            document,
            clip(&window, plate),
            Time::ZERO,
            document.knowledge(),
        )
        .unwrap();
        area.size.x / 2.0
    };
    assert!(places(&window) >= edge, "{} и {edge}", places(&window));
    let before = places(&window);

    // Одна отмена возвращает и расстановку, и выбор фигуры.
    window.press(Modifiers::CTRL, Key::Z);
    assert!(copies(&window, star).guide().is_empty());
    arrange(&mut window, "Along a shape");

    let mut document = window.harness.state().document().clone();
    let (start, end) = {
        let plate = clip(&window, plate);
        (plate.start().ticks(), plate.end().ticks())
    };
    let half = document
        .split_clip(plate, Time::from_ticks((start + end) / 2))
        .unwrap();
    let guide = document.clip(star).unwrap().copies().unwrap().guide();
    assert_eq!(guide, [plate, half], "ведут обе половины");

    let delete = EditorCommand::DeleteClips {
        clips: vec![plate],
        gap: crate::model::project::GapPolicy::Keep,
        links: crate::model::project::LinkPolicy::PreserveLinks,
    };
    let actions = vec![EditorAction::Command(delete)];
    window.app().apply_actions(actions);
    window.settle();
    assert!(copies(&window, star).guide().is_empty());
    assert!(places(&window) < before, "звезда снова одна");
}

/// Рамка в плеере держит всю стену: угол стены растягивает её целиком, а сама фигура размер не меняет. Стоит
/// вернуть одну картинку — углы снова у фигуры.
#[test]
fn the_frame_in_the_player_holds_the_whole_wall() {
    const CORNER: &str = "Shape: bottom right";
    let (mut window, id) = with_rectangle();
    let alone = window.harness.get_by_label(CORNER).rect().center();
    let middle = window.harness.get_by_label("Shape: top left").rect();
    let middle = middle.center().lerp(alone, 0.5);
    let points_per_pixel = (alone.x - middle.x) * 2.0 / width(&window, id);
    let shape = clip(&window, id).shape().cloned();

    press(&mut window, "Add copies");
    assert!(window.harness.query_by_label(CORNER).is_none());
    let wall = {
        let document = &window.harness.state().controller.known();
        visible_area(
            document,
            clip(&window, id),
            Time::ZERO,
            document.knowledge(),
        )
        .unwrap()
    };
    let corner = middle + Vec2::new(wall.size.x, wall.size.y) * points_per_pixel / 2.0;
    super::mask_tests::drag(&mut window, corner, (middle - corner) * 0.2);
    let scale = clip(&window, id).style().scale_x();
    assert!((scale - 80.0).abs() < 1.0, "{scale}");
    assert_eq!(clip(&window, id).shape().cloned(), shape);

    press(&mut window, "Remove copies");
    let corner = window.harness.get_by_label(CORNER).rect().center();
    super::mask_tests::drag(&mut window, corner, Vec2::new(40.0, 20.0));
    assert_eq!(clip(&window, id).style().scale_x(), scale);
    assert_ne!(clip(&window, id).shape().cloned(), shape);
}

/// Над названием ручки одна подсказка, а не две одинаковых.
#[test]
fn a_knob_explains_itself_once() {
    let (mut window, _) = with_rectangle();
    press(&mut window, "Add copies");
    let across = {
        let named = window.harness.get_all_by_label("Across");
        let places = named.map(|node| node.rect().center());
        places
            .min_by(|one, other| one.x.total_cmp(&other.x))
            .unwrap()
    };
    window.harness.event(egui::Event::PointerMoved(across));
    // Подсказка ждёт, пока рука остановится.
    window.harness.run_steps(120);
    let hints = window
        .harness
        .query_all_by_label_contains("How many copies stand in a row");
    assert_eq!(hints.count(), 1);
}

/// Изменённая ручка в свёрнутой группе видна по точке у её названия, а в раскрытой точка не нужна.
#[test]
fn a_folded_group_shows_that_something_inside_is_changed() {
    const DOT: &str = "Each copy has changes";
    let (mut window, clip) = with_rectangle();
    press(&mut window, "Add copies");
    assert!(window.harness.query_by_label(DOT).is_none());
    let values = [(CopiesKnob::EachTurn.id(), property::KnobValue::Number(20.0))];
    let edit = crate::editor::CopiesEdit::Values(values.into());
    let command = EditorCommand::EditCopies { clip, edit };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    assert!(window.harness.query_by_label(DOT).is_some());
    press(&mut window, "Show Each copy settings");
    assert!(window.harness.query_by_label(DOT).is_none());
}

/// «In turn» у появления: середина стены уже стоит, углы ещё не появились. Рамка при этом ждёт всю стену на
/// месте, а порядок меняется одним выбором.
#[test]
fn copies_appear_in_turn_from_the_middle() {
    let (mut window, id) = with_rectangle();
    press(&mut window, "Add copies");
    super::motion_tests::add(&mut window, MotionPlace::In, "Fade");
    let frame = width(&window, id);
    let places = {
        let own = clip(&window, id);
        let columns = number(&window, id, CopiesKnob::Columns);
        let step = copies(&window, id).vector_at(CopiesKnob::Spacing, Time::ZERO);
        let corner = MaskVector::new(step.x * (columns - 1.0) / 2.0, 0.0);
        let near = step.x * ((columns + 1.0) % 2.0) / 2.0;
        [MaskVector::new(near, 0.0), corner].map(|place| own.style().on_frame(place))
    };
    let rows = number(&window, id, CopiesKnob::Rows);
    assert_eq!(rows % 2.0, 1.0, "средний ряд нужен для проверки");
    let red = |window: &mut Window, place| i32::from(color_at_moment(window, place, 0.35)[0]);
    let together = places.map(|place| red(&mut window, place));
    assert!((together[0] - together[1]).abs() < 4, "{together:?}");

    press(&mut window, "In turn");
    let motion = clip(&window, id).motions().as_slice()[0].kind().clone();
    assert!(motion.goes_by_copies());
    let in_turn = places.map(|place| red(&mut window, place));
    assert!(in_turn[0] > in_turn[1] + 40, "{in_turn:?}");
    assert_eq!(width(&window, id), frame);
    window.press(Modifiers::CTRL, Key::Z);
    let motion = clip(&window, id).motions().as_slice()[0].kind().clone();
    assert!(!motion.goes_by_copies());
}

/// Экранное место ручки зоны по её имени.
fn grip(window: &Window, name: &str) -> egui::Pos2 {
    window.harness.get_by_label(name).rect().center()
}

/// Кнопка кладёт зону на середину стены, и копии там сразу крупнее. Зону ведут за середину, размер меняют за
/// край, мягкость — за внутреннюю линию; каждая протяжка — одна запись в истории.
#[test]
fn a_zone_is_led_by_hand_on_the_picture() {
    let (mut window, id) = with_rectangle();
    press(&mut window, "Add copies");
    let frame = width(&window, id);
    let step = copies(&window, id).vector_at(CopiesKnob::Spacing, Time::ZERO);
    let gap = MaskVector::new(step.x * 0.5, 0.0);
    let bare = [0, 0, 0];
    assert_eq!(color_at(&mut window, gap), bare, "между копиями пусто");
    press(&mut window, "Add zone");
    let zone = |window: &Window| copies(window, id).zones_at(Time::ZERO)[0];
    let fresh = zone(&window);
    assert_ne!(
        color_at(&mut window, gap),
        bare,
        "копия в зоне доросла до соседки"
    );
    assert_eq!(width(&window, id), frame, "рамка стены от зоны не скачет");

    let middle = grip(&window, "Zone 1 on the picture");
    drag(&mut window, middle, Vec2::new(60.0, 30.0));
    let moved = zone(&window);
    assert!(moved.place.x > fresh.place.x + 30.0 && moved.place.y > fresh.place.y + 15.0);
    assert_eq!(moved.reach(), fresh.reach());
    let edge = grip(&window, "Zone 1 edge");
    drag(&mut window, edge, Vec2::new(40.0, 0.0));
    let grown = zone(&window);
    assert!(grown.reach().x > moved.reach().x + 20.0, "{grown:?}");
    assert_eq!(grown.place, moved.place);
    let soft = grip(&window, "Zone 1 soft edge");
    drag(&mut window, soft, Vec2::new(-15.0, 0.0));
    assert!(zone(&window).soft < grown.soft);

    for expected in [grown, moved, fresh] {
        window.press(Modifiers::CTRL, Key::Z);
        assert_eq!(zone(&window), expected);
    }
    press(&mut window, "Remove zone");
    assert_eq!(copies(&window, id).zones().count(), 0);
}

/// Ромбик у места зоны и протяжка в другое время — зона едет сама. Вторая зона открывается своим номером.
#[test]
fn a_zone_moves_by_keys() {
    let (mut window, id) = with_rectangle();
    press(&mut window, "Add copies");
    press(&mut window, "Add zone");
    press(&mut window, "Add Zone 1: Place keyframe at the playhead");
    window.seek(1.0);
    let middle = grip(&window, "Zone 1 on the picture");
    drag(&mut window, middle, Vec2::new(80.0, 0.0));
    let at = |moment: f64| {
        let copies = copies(&window, id);
        copies.zones_at(seconds(moment))[0].place.x
    };
    let way = [0.0, 0.5, 1.0].map(at);
    assert!(way[0] < way[1] && way[1] < way[2], "{way:?}");

    let opened = |window: &Window| {
        let desk = &window.harness.state().state.zones;
        let zone = desk.open_of(clip(window, id));
        zone.map(|zone| copies(window, id).zone_name(zone))
    };
    press(&mut window, "Add zone");
    assert_eq!(opened(&window).as_deref(), Some("Zone 2"));
    press(&mut window, "Zone 1");
    assert_eq!(opened(&window).as_deref(), Some("Zone 1"));
    // Отменённая зона своего номера не вернёт, а человек видит прежний счёт.
    press(&mut window, "Add zone");
    window.press(Modifiers::CTRL, Key::Z);
    press(&mut window, "Add zone");
    assert_eq!(opened(&window).as_deref(), Some("Zone 3"));
}

/// Кольцо внутри пустое, поэтому зона ложится на первую копию, а не в середину: видно, что она делает.
#[test]
fn the_first_zone_of_a_ring_lies_on_a_copy() {
    let (mut window, id) = with_rectangle();
    press(&mut window, "Add copies");
    let circle = KnobValue::Choice(Id::new("circle").unwrap());
    let edit = CopiesEdit::Values([(CopiesKnob::Arrange.id(), circle)].into());
    let command = EditorCommand::EditCopies { clip: id, edit };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    press(&mut window, "Add zone");
    let zone = copies(&window, id).zones_at(Time::ZERO)[0];
    let radius = number(&window, id, CopiesKnob::Radius);
    let away = zone.place.minus(MaskVector::new(0.0, -radius)).length();
    assert!(away < 1.0, "{:?} вместо верха кольца {radius}", zone.place);
}
