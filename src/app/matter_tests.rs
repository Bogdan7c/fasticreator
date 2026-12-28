//! Вода, песок и снег глазами того, кто монтирует: плитка, список веществ, предмет-сосуд и стрелка струи.
use super::{
    editing_tests::{Window, seconds},
    object_desk::tests::{is_shown, press, wait},
    particle_meeting_tests::choose,
};
use crate::{
    editor::{EditorAction, EditorCommand, PhysicsEdit},
    library::{CreativeEntry, WorldPiece},
    model::{
        ids::ClipId,
        physics::{ComesFrom, MatterKind, Physics, PhysicsKnob, PhysicsRole},
        project::Clip,
        shape::ShapeKind,
        time::Time,
    },
};
use egui::{Event, Modifiers, Vec2};
use egui_kittest::kittest::Queryable as _;
use property::KnobValue;

fn clip(window: &Window, id: ClipId) -> &Clip {
    window.harness.state().document().clip(id).unwrap()
}

fn physics(window: &Window, id: ClipId) -> &Physics {
    clip(window, id).physics().unwrap()
}

fn number(window: &Window, id: ClipId, knob: PhysicsKnob) -> f32 {
    let Some(KnobValue::Number(value)) = physics(window, id).constant(knob.id()) else {
        panic!("{knob:?} — не число");
    };
    value
}

/// Льёт вещество с плитки и отдаёт его клип, который остался выделенным.
fn pour(window: &mut Window, kind: MatterKind) -> ClipId {
    window.app().create_world_piece(WorldPiece::Matter(kind));
    wait(window);
    let chosen = window.app().state.selection().clips().to_vec();
    assert_eq!(chosen.len(), 1);
    chosen[0]
}

/// Есть ли такая подпись хоть в одном месте окна.
fn has(window: &Window, label: &str) -> bool {
    window.harness.query_all_by_label(label).next().is_some()
}

fn window() -> Window {
    let mut window = Window::new();
    window.harness.set_size(Vec2::new(1700.0, 1400.0));
    window
}

/// Вода льётся оттуда, где стоит курсор, и не дольше, чем разрешено настройкой.
#[test]
fn matter_starts_at_the_playhead_and_its_length_is_a_setting() {
    let mut window = window();
    window.seek(1.0);
    let water = pour(&mut window, MatterKind::Water);
    let end = window.app().document().content_duration();
    let range = clip(&window, water).timeline();
    assert_eq!(range.start(), seconds(1.0));
    assert!(range.end() >= end);

    window.app().change_settings(|own| own.matter_seconds = 2.0);
    let short = pour(&mut window, MatterKind::Sand);
    let length = |window: &Window, id| -> Time {
        let range = clip(window, id).timeline();
        Time::from_ticks(range.end().ticks() - range.start().ticks())
    };
    assert_eq!(length(&window, short), seconds(2.0));
    // Нелепое число из файла не ломает плитку.
    window
        .app()
        .change_settings(|own| own.matter_seconds = f32::NAN);
    let usual = pour(&mut window, MatterKind::Snow);
    assert!(length(&window, usual) >= seconds(1.0));
}

/// Вещество меняют списком: имя и обычный цвет идут за ним, а одна отмена возвращает прежнее.
#[test]
fn the_kind_is_changed_in_the_inspector() {
    let mut window = window();
    let own = pour(&mut window, MatterKind::Water);
    let before = physics(&window, own).tint_at(Time::ZERO);
    assert!(has(&window, "Splash") && !has(&window, "Slope"));
    choose(&mut window, "Kind", "Sand");
    assert_eq!(physics(&window, own).matter(), Some(MatterKind::Sand));
    assert_eq!(clip(&window, own).title(), "Sand");
    assert_ne!(physics(&window, own).tint_at(Time::ZERO), before);
    assert!(has(&window, "Slope") && !has(&window, "Splash"));
    // Перекрашенный песок сбросом возвращается к песочному, а не к синему.
    let tint = PhysicsKnob::Tint.knob();
    let sandy = physics(&window, own).factory(tint, 1.0);
    assert_eq!(
        physics(&window, own).constant(tint.id()),
        Some(sandy.clone())
    );
    assert_ne!(sandy, tint.default());
    window.press(Modifiers::CTRL, egui::Key::Z);
    window.settle();
    assert_eq!(physics(&window, own).matter(), Some(MatterKind::Water));
    assert_eq!(clip(&window, own).title(), "Water");
}

/// «Наполняет предмет» сразу берёт ближний предмет, а рассыпавшийся предмет прячется кнопкой.
#[test]
fn a_vessel_is_taken_at_once_and_a_crumbled_object_is_hidden() {
    let mut window = window();
    let entry = CreativeEntry::Shape(ShapeKind::Star);
    window.app().create_text(entry, Time::ZERO);
    window.settle();
    let star = window.app().state.selection().clips()[0];
    window.seek(0.0);
    let own = pour(&mut window, MatterKind::Water);
    assert!(is_shown(&window, "Transform"));
    choose(&mut window, "Comes from", "Fills an object");
    let held = physics(&window, own).grips()[0].clone().unwrap();
    assert_eq!(held.pieces, [star]);
    // Место задаёт предмет: своих Transform и стрелки у воды больше нет.
    wait(&mut window);
    assert!(!is_shown(&window, "Transform") && !is_shown(&window, "Stream arrow"));
    assert!(!is_shown(&window, "Hide the object itself"));

    choose(&mut window, "Comes from", "An object's shape");
    assert_eq!(physics(&window, own).comes_from(), ComesFrom::Object);
    window.click("Hide the object itself");
    assert!(!clip(&window, star).enabled());
    window.click("Show the object itself");
    assert!(clip(&window, star).enabled());
}

/// Стрелку струи тянут по картинке: меняются направление и скорость, а поперечной ручкой — ширина.
#[test]
fn the_stream_is_aimed_by_hand_as_one_undo_step() {
    let mut window = window();
    let own = pour(&mut window, MatterKind::Water);
    let drag = |window: &mut Window, name: &str, by: Vec2| {
        let at = window.harness.get_by_label(name).rect().center();
        window.harness.event(Event::PointerMoved(at));
        window.harness.step();
        press(window, at, true, Modifiers::NONE);
        for share in [0.25, 0.5, 0.75, 1.0] {
            window.harness.event(Event::PointerMoved(at + by * share));
            window.harness.step();
        }
        press(window, at + by, false, Modifiers::NONE);
        wait(window);
    };
    let known = [
        PhysicsKnob::Aim,
        PhysicsKnob::JetSpeed,
        PhysicsKnob::JetWidth,
    ];
    let read = |window: &Window| known.map(|knob| number(window, own, knob));
    let before = read(&window);
    // Стрелка смотрит вниз: рука уводит её вправо.
    drag(&mut window, "Stream arrow", Vec2::new(120.0, 0.0));
    let aimed = read(&window);
    assert!(aimed[0] < before[0] - 10.0, "{before:?} → {aimed:?}");
    assert!(aimed[1] > before[1] && aimed[2] == before[2]);
    drag(&mut window, "Stream width", Vec2::new(-30.0, 30.0));
    assert_ne!(read(&window)[2], aimed[2]);
    for step in [aimed, before] {
        window.press(Modifiers::CTRL, egui::Key::Z);
        window.settle();
        assert_eq!(read(&window), step);
    }
}

/// Титр, который до песка стоял сам, стоит и дальше, а кончается там, где начал рассыпаться. Песок его при этом помнит.
#[test]
fn an_object_seen_before_ends_where_the_sand_begins() {
    let mut window = window();
    let entry = CreativeEntry::Shape(ShapeKind::Star);
    window.app().create_text(entry, Time::ZERO);
    window.settle();
    let star = window.app().state.selection().clips()[0];
    window.seek(1.0);
    let sand = pour(&mut window, MatterKind::Sand);
    choose(&mut window, "Comes from", "An object's shape");
    window.click("Hide the object itself");
    let left = clip(&window, star);
    assert!(left.enabled());
    assert_eq!((left.start(), left.end()), (Time::ZERO, seconds(1.0)));
    // Прятать больше нечего, а выбор предмета на месте.
    assert!(!has(&window, "Hide the object itself") && !has(&window, "Show the object itself"));
    assert_eq!(
        physics(&window, sand).grips()[0].clone().unwrap().pieces,
        [star]
    );
    let document = window.app().document();
    assert!(
        document
            .forms_beside(sand)
            .iter()
            .any(|own| own.id() == star)
    );
}

/// Две графики с падающим внутри: у каждой появляется «Inside», а названная в «Only…» соседка входит в общий мир сама.
#[test]
fn a_graphic_lets_its_parts_out_to_fall_with_the_others() {
    let mut window = window();
    let graphic = |window: &mut Window, role: PhysicsRole| {
        // Выделенная графика приняла бы новую фигуру внутрь.
        window.app().state.clear_selection();
        window.app().create_shape(ShapeKind::Rectangle);
        wait(window);
        let shape = window.app().state.selection().clips()[0];
        let edit = PhysicsEdit::Add(Box::new(Physics::new(role)));
        let command = EditorCommand::EditPhysics { clip: shape, edit };
        window
            .app()
            .apply_actions(vec![EditorAction::Command(command)]);
        window.app().compound_selection();
        wait(window);
        window.app().state.selection().clips()[0]
    };
    let standing = graphic(&mut window, PhysicsRole::Obstacle);
    let falling = graphic(&mut window, PhysicsRole::Solid);
    window.click("Add animation");
    window.click("Physics");
    window.click("Physics: Inside");
    assert!(clip(&window, falling).joins_in());
    assert!(is_shown(&window, "falls together with everything around"));
    assert!(!is_shown(&window, "Bounce"), "ручек тела у графики нет");
    assert!(!clip(&window, standing).joins_in());

    choose(&mut window, "Collides with", "Only…");
    let name = clip(&window, standing).title().to_owned();
    let row = window.harness.get_all_by_label(&name).last().unwrap();
    row.click();
    wait(&mut window);
    assert!(clip(&window, standing).joins_in());
    assert_eq!(physics(&window, falling).named(), [standing]);
    // Графике, которую сплющили, говорят, почему она падает сама по себе.
    let project = window.app();
    let mut style = project.document().clip(falling).unwrap().style().clone();
    style.set_uniform_scale(false);
    style.set_scale_axes(100.0, 40.0);
    let clip = falling;
    let command = EditorCommand::SetClipStyle { clip, style };
    project.apply_actions(vec![EditorAction::Command(command)]);
    wait(&mut window);
    assert!(is_shown(&window, "Scale the graphic evenly"));
}
