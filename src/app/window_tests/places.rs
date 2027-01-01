//! Программа советует другое место: переходит туда человек, своей же дорогой. И просьбы о месте, из которого он ушёл.
use super::*;
use crate::{
    app::{
        title_actions::typing_tests,
        tracking_desk::tests::{draw_box, finish, objects, opened},
    },
    editor::CompoundEdit,
    model::{
        mask::{MaskOwner, MaskVector},
        project::{FrameEdit, LinkPolicy, LookEdit, SequenceId},
        settings::FrameAspectPreset,
        table::TableSpec,
    },
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2, accesskit::Role};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use kernel::reasons;
use operations::reasons as language;
use protocol::{Place, Sequence, VariantId, window::WindowBusy};

fn folded(desk: &mut Desk) -> ClipId {
    let second = desk.video(1);
    desk.run(EditorCommand::Compound(CompoundEdit::Fold {
        clips: vec![second],
        links: LinkPolicy::IgnoreLinks,
        center: None,
    }));
    desk.app().state.selection().clips()[0]
}

pub(super) fn people(desk: &mut Desk) -> ObjectId {
    let sheet = sheets::read_cells("Name\nOne").unwrap().sheet;
    let table = desk.app().add_table(TableSpec {
        name: "People".to_owned(),
        sheet,
        file: None,
        mark: None,
    });
    desk.app().close_table();
    desk.window().settle();
    ObjectId::Table(table.unwrap().value())
}

/// Советует место и проверяет: в окне не изменилось ничего. Дальше человек нажимает Show.
fn go_by_advice(desk: &mut Desk, input: Value, title: &str) {
    let before = (uncounted(desk.state()), everything_but_time(desk.app()));
    desk.done("window.point_at", input.clone());
    let after = (uncounted(desk.state()), everything_but_time(desk.app()));
    assert_eq!(before, after, "{input}");
    desk.window().settle();
    let advice = format!("Helper suggests looking at {title}");
    assert!(desk.reads(&advice), "{advice}");
    desk.window().click("Show");
    assert!(!desk.is_shown("Show"), "{input}: подпись осталась");
}

/// Графика, вид, формат, ветка и таблица. Окно стоит где стояло, пока человек не нажмёт Show, а по нему он на месте, о котором
/// говорили.
#[test]
fn a_place_is_opened_by_the_person() {
    let mut desk = Desk::new();
    let table = people(&mut desk);
    let main = desk.state().place;
    desk.run(EditorCommand::Frames(FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: "Tall".to_owned(),
    }));
    let tall = desk.state().place;
    let to = |place: &Place| json!({ "place": place, "at": "place" });
    go_by_advice(&mut desk, to(&main), "the 16:9 format");
    assert_eq!(desk.state().place, main);
    go_by_advice(&mut desk, to(&tall), "the Tall format");
    assert_eq!(desk.state().place, tall);
    desk.app().wear_format(None);

    let graphic = folded(&mut desk);
    let compound = desk.app().document().clip(graphic).unwrap().compound();
    desk.app().open_compound_clip(graphic);
    desk.window().settle();
    let first = desk.state().place;
    desk.run(EditorCommand::Compound(CompoundEdit::Look {
        compound: compound.unwrap(),
        edit: LookEdit::Add { like: None },
    }));
    let worn = desk.state().place;
    assert!(worn.look.is_some(), "новый вид не надет");
    go_by_advice(&mut desk, to(&first), "“");
    assert_eq!(desk.state().place, first);
    go_by_advice(&mut desk, to(&worn), "“");
    assert_eq!(desk.state().place, worn);
    go_by_advice(&mut desk, to(&main), "the main timeline");
    assert_eq!(desk.state().place, main);
    go_by_advice(&mut desk, to(&first), "“Compound 1”");
    assert_eq!(desk.state().place, first);

    // Таблица закрывает любой монтаж: из графики ради неё не выходят.
    let object = json!({ "place": main, "at": { "object": table } });
    go_by_advice(&mut desk, object.clone(), "“People”");
    let state = desk.state();
    assert_eq!(
        (state.place, state.open.table),
        (first.clone(), Some(table))
    );
    go_by_advice(&mut desk, to(&first), "“Compound 1”");
    assert_eq!(
        desk.state().open.table,
        None,
        "монтажа за таблицей не видно"
    );

    let warm = desk.app().controller.make_variant("Warm").unwrap();
    desk.window().settle();
    let warm = Place::root(warm);
    go_by_advice(&mut desk, to(&warm), "variant “Warm”");
    assert_eq!(desk.state().place, warm);
}

/// Человек пришёл туда сам или стоит там и так: советовать больше нечего.
#[test]
fn advice_ends_where_the_person_already_is() {
    let mut desk = Desk::new();
    let here = desk.state().place;
    desk.done("window.point_at", json!({ "place": here, "at": "place" }));
    assert!(desk.app().state.pointing.is_empty());
    let table = people(&mut desk);
    desk.point(json!({ "object": table }), "names are here");
    assert!(desk.is_shown("Show"));
    let own = desk.app().document().tables().iter().next().unwrap().id();
    desk.app().open_table(own);
    desk.window().settle();
    assert!(desk.app().state.pointing.is_empty());

    let variant = desk.app().controller.make_variant("Try").unwrap();
    let place = Place::root(variant);
    desk.done("window.point_at", json!({ "place": place, "at": "place" }));
    assert!(!desk.app().state.pointing.is_empty());
    assert!(desk.app().show_variant(variant));
    desk.app().close_table();
    desk.window().settle();
    assert!(desk.app().state.pointing.is_empty());
    // Ветку убрали раньше, чем человек посмотрел.
    assert!(desk.app().show_variant(VariantId::MAIN));
    desk.done("window.point_at", json!({ "place": place, "at": "place" }));
    let controller = &mut desk.app().controller;
    let wanted = controller.removal_of(variant);
    controller.remove_variant(wanted).unwrap();
    desk.window().settle();
    assert!(desk.app().state.pointing.is_empty());
}

/// Щёлкает по Show и проверяет, что он погашен, рядом сказано почему, а начатое человеком цело.
fn show_is_off(desk: &mut Desk, why: &str) {
    let before = everything_but_time(desk.app());
    assert!(desk.is_shown(why), "не сказано: {why}");
    let button = {
        let mut buttons = desk.window().harness.get_all_by_label_contains("Show");
        let button = buttons.find(|node| node.accesskit_node().is_disabled());
        button.expect("Show не погашен").rect().center()
    };
    desk.window()
        .click_at(button, PointerButton::Primary, Modifiers::NONE);
    assert_eq!(everything_but_time(desk.app()), before, "{why}");
}

/// Обрезку и контур маски Show не принимает и не бросает. Закончил человек сам — и кнопка работает.
#[test]
fn show_waits_for_what_the_person_began() {
    let mut desk = Desk::new();
    let main = desk.state().place;
    desk.run(EditorCommand::Frames(FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: "Tall".to_owned(),
    }));
    let first = desk.video(0);
    let crop = |desk: &mut Desk| desk.window().press(Modifiers::SHIFT, Key::C);
    let draw = |desk: &mut Desk| {
        let state = &mut desk.app().state;
        state.draw_mask(first, MaskOwner::Clip);
        state.place_contour_point(MaskVector::new(10.0, 10.0));
        state.place_contour_point(MaskVector::new(30.0, 10.0));
        desk.window().settle();
    };
    desk.done("window.point_at", json!({ "place": main, "at": "place" }));
    let begin: [&dyn Fn(&mut Desk); 2] = [&crop, &draw];
    for (begin, why) in begin
        .into_iter()
        .zip(["Finish the crop first", "Finish the current change first"])
    {
        desk.app().state.select_clip(first);
        desk.window().settle();
        begin(&mut desk);
        show_is_off(&mut desk, why);
        desk.window().press(Modifiers::NONE, Key::Escape);
        assert!(desk.is_shown("Show"), "{why}: подпись пропала");
    }
    desk.window().click("Show");
    assert_eq!(desk.state().place, main);
}

/// Титр на кадре ещё набирают: Show его не закрывает.
#[test]
fn show_waits_for_a_title() {
    let (harness, title) = typing_tests::typing_in("Title");
    let mut desk = Desk::around(Window::around(harness));
    desk.point(json!({ "object": clip(title) }), "too long");
    show_is_off(&mut desk, "Finish typing first");
    assert!(desk.app().state.title_tool.writing().is_some());
}

/// В поиске терять нечего, и Show отвечает с первого щелчка. Недописанное число пропало бы: его ждут.
#[test]
fn show_waits_for_a_number_but_not_for_a_search() {
    let mut desk = Desk::new();
    let (first, second) = (desk.video(0), desk.video(1));
    desk.window().harness.set_size(Vec2::new(1700.0, 1100.0));
    desk.app().state.select_clip(first);
    desk.point(json!({ "object": clip(second) }), "here");
    let harness = &desk.window().harness;
    let slider = harness.get_by_role_and_label(Role::Slider, "Opacity");
    let slider = slider.rect();
    let number = Pos2::new(slider.right() + 30.0, slider.center().y);
    let search = harness.get_all_by_role(Role::TextInput).next();
    let search = search.expect("поле поиска в библиотеке").rect().center();
    let press = |desk: &mut Desk, at: Pos2| {
        desk.window()
            .click_at(at, PointerButton::Primary, Modifiers::NONE);
    };
    press(&mut desk, number);
    desk.window().harness.event(Event::Text("55".to_owned()));
    desk.window().settle();
    assert!(desk.is_shown("Finish typing first"));
    desk.window().press(Modifiers::NONE, Key::Escape);

    press(&mut desk, search);
    desk.window().harness.event(Event::Text("talk".to_owned()));
    desk.window().settle();
    assert_eq!(desk.app().state.library.query.search, "talk");
    assert_eq!(desk.state().busy, Some(WindowBusy::Typing));
    let show = desk.window().harness.get_by_label("Show").rect().center();
    press(&mut desk, show);
    assert_eq!(desk.state().chosen.clips, [clip(second)]);
    assert_eq!(desk.app().state.library.query.search, "talk");
}

/// Чего нет, то и не советуют: у каждой пропажи своя причина.
#[test]
fn a_lost_place_is_refused_with_the_reason() {
    let mut desk = Desk::new();
    let graphic = folded(&mut desk);
    let compound = desk.app().document().clip(graphic).unwrap().compound();
    let main = Place::root(VariantId::MAIN);
    let inside = |number| Place {
        sequence: Sequence::Compound(number),
        ..main.clone()
    };
    let mut no_look = serde_json::to_value(inside(compound.unwrap().value())).unwrap();
    no_look["look"] = json!("no-such-look");
    let mut no_format = serde_json::to_value(&main).unwrap();
    no_format["format"] = json!("no-such-format");
    for (place, reason) in [
        (
            json!(Place::root(VariantId(77))),
            reasons::VARIANT_NOT_FOUND,
        ),
        (json!(inside(9_999)), language::SEQUENCE_GONE),
        (no_look, language::LOOK_GONE),
        (no_format, language::FORMAT_GONE),
    ] {
        let input = json!({ "place": place, "at": "place" });
        assert_eq!(desk.refused("window.point_at", input), reason, "{place}");
    }
    let lost = json!({ "at": { "object": ObjectId::Table(9_999) } });
    let refused = desk.refused("window.point_at", lost);
    assert_eq!(refused, language::TABLE_NOT_FOUND);
    assert!(desk.app().state.pointing.is_empty());
}

/// Пока просьба ждала, человек вошёл в графику. Время и номера там другие, и просьба не исполнена ни там, ни тут.
#[test]
fn a_wish_about_the_place_he_left_is_not_done() {
    let mut desk = Desk::new();
    let first = json!({ "object": clip(desk.video(0)) });
    let graphic = folded(&mut desk);
    desk.window().seek(6.0);
    for (action, input) in [
        ("window.point_at", json!({ "at": first })),
        ("window.point_at", json!({ "at": "place" })),
        ("window.point_at", json!({ "at": "nothing" })),
        ("player.seek", json!({ "at": "1s" })),
        ("player.play", json!({ "from": "1s", "until": "2s" })),
        ("player.play", json!({})),
    ] {
        let refused = desk.queued(
            |client| client.act(action, input),
            |desk| {
                desk.app().open_compound_clip(graphic);
            },
        );
        let error = refused.unwrap_err();
        assert_eq!(error.reason(), Some(reasons::WINDOW_MOVED), "{action}");
        let now: Value = error.refusal().unwrap().details["place"].clone();
        let state = desk.state();
        assert_eq!(now, serde_json::to_value(&state.place).unwrap());
        assert_eq!(
            (state.player.at.as_str(), state.player.is_playing),
            ("2s", false)
        );
        assert!(desk.app().state.pointing.is_empty(), "{action}");
        desk.app().open_sequence(SequenceId::Root);
        desk.window().settle();
    }
    // Место названо: подсветка ждёт там, где бы человек теперь ни был.
    let named = json!({ "place": Place::root(VariantId::MAIN), "at": first });
    let act = |client: Client| client.act("window.point_at", named);
    let leave = |desk: &mut Desk| {
        desk.app().open_compound_clip(graphic);
    };
    desk.queued(act, leave).unwrap();
    assert_eq!(desk.app().state.pointing.waiting(), 0);
    assert!(desk.is_shown("Show"));
    desk.app().open_sequence(SequenceId::Root);
    desk.window().settle();
    // Остановить просят то, что звучит: где человек теперь, не важно.
    desk.queued(
        |client| client.pause(),
        |desk| {
            desk.app().open_compound_clip(graphic);
        },
    )
    .unwrap();
}

/// Программа назвала снимок, на который смотрела. Место с тех пор сменилось — отказ сразу, а прочее в окне менять не мешает.
#[test]
fn an_old_picture_of_another_place_is_not_enough() {
    let mut desk = Desk::new();
    let graphic = folded(&mut desk);
    let seen = desk.state().version;
    desk.window().seek(3.0);
    desk.app().state.select_nothing();
    desk.window().settle();
    assert!(desk.state().version > seen);
    desk.done("player.seek", json!({ "at": "1s", "version": seen }));
    desk.app().open_compound_clip(graphic);
    desk.window().settle();
    let late = desk.refused("player.seek", json!({ "at": "2s", "version": seen }));
    assert_eq!(late, reasons::WINDOW_MOVED);
    let object = json!({ "object": clip(graphic) });
    let late = json!({ "at": object, "version": seen });
    assert_eq!(desk.refused("window.point_at", late), reasons::WINDOW_MOVED);
    // Назвал место сам — сверять его не с чем.
    let main = Place::root(VariantId::MAIN);
    let named = json!({ "place": main, "at": object, "version": seen });
    desk.done("window.point_at", named);
    let now = desk.state().version;
    desk.done("player.seek", json!({ "at": "2s", "version": now }));
}

/// Программа добавила клип и тут же указала на него: окно о нём уже знает, даже когда то и другое пришло между двумя шагами кадра.
#[test]
fn what_a_program_just_made_is_found() {
    let mut desk = Desk::new();
    desk.queued(
        |client| {
            let place = Place::root(VariantId::MAIN);
            let now = client.situation().unwrap().revision;
            let edit = client.edit(place, now);
            let receipt = edit.command("marker.add", json!({ "at": "7s" })).send();
            let marker = receipt.unwrap().created.first().unwrap().object.clone();
            client.point_at(PointTarget::Object(marker), None)
        },
        |desk| {
            let context = desk.window().harness.ctx.clone();
            desk.app().follow_door(&context);
        },
    )
    .unwrap();
    let marker = desk.app().document().markers()[0].id();
    assert!(desk.app().state.pointing.at_marker(marker).is_some());
}

/// На отслеженный предмет указывают клипом, на котором он виден, а по Show открыт его путь.
#[test]
fn a_tracked_object_is_opened_by_the_person() {
    let (mut window, _) = opened();
    window.click("Track an object");
    draw_box(&mut window);
    finish(&mut window);
    let object = objects(&window)[0].0;
    window.app().state.track_tool.close_object();
    window.app().state.select_nothing();
    window.settle();
    let mut desk = Desk::around(window);
    let name = ObjectId::TrackedObject(object.value());
    desk.point(json!({ "object": name }), "it is lost here");
    assert_eq!(desk.state().open.tracked_object, None);
    let video = desk.video(0);
    assert!(desk.app().state.pointing.at_clip(video).is_some());
    desk.window().click("Show");
    assert_eq!(desk.state().open.tracked_object, Some(name));
    assert_eq!(desk.app().state.track_tool.open_object(), Some(object));
    let key = Key::Escape;
    desk.window().press(Modifiers::NONE, key);
}
