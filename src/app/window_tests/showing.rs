//! Программа открывает другое место: то же, что щелчок человека, и вернуться он может одним.
use super::*;
use crate::{
    app::tracking_desk::tests::{draw_box, finish, objects, opened},
    editor::CompoundEdit,
    model::{
        project::{FrameEdit, LinkPolicy, LookEdit, SequenceId},
        settings::FrameAspectPreset,
        table::TableSpec,
    },
    state::EditorInputZone,
};
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use kernel::reasons;
use operations::reasons as language;
use protocol::{Place, Sequence, VariantId};

fn folded(desk: &mut Desk) -> ClipId {
    let second = desk.video(1);
    desk.run(EditorCommand::Compound(CompoundEdit::Fold {
        clips: vec![second],
        links: LinkPolicy::IgnoreLinks,
        center: None,
    }));
    desk.app().state.selection().clips()[0]
}

fn people(desk: &mut Desk) -> ObjectId {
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

/// Внутрь графики, в ветку и обратно: место в снимке то, о котором просили, а чего нет — отказ, и окно осталось где было.
#[test]
fn a_place_is_shown_and_told() {
    let mut desk = Desk::new();
    let graphic = folded(&mut desk);
    let main = desk.state().place;
    assert_eq!(main, Place::root(VariantId::MAIN));
    let document = desk.app().document();
    let compound = document.clip(graphic).unwrap().compound().unwrap();
    let inside = Place {
        sequence: Sequence::Compound(compound.value()),
        ..main.clone()
    };
    desk.done("window.show", json!({ "place": inside }));
    assert_eq!(desk.state().place, inside);
    desk.done("window.show", json!({ "place": main }));
    assert_eq!(desk.app().controller.place().sequence, SequenceId::Root);

    let variant = desk.app().controller.make_variant("Try").unwrap();
    desk.window().settle();
    desk.done("window.show", json!({ "place": Place::root(variant) }));
    assert_eq!(desk.app().controller.variant(), variant);
    let there = desk.state().place;
    let lost = json!({ "place": Place::root(VariantId(77)) });
    assert_eq!(
        desk.refused("window.show", lost),
        reasons::VARIANT_NOT_FOUND
    );
    let lost = Place {
        sequence: Sequence::Compound(9_999),
        ..main
    };
    let refused = desk.refused("window.show", json!({ "place": lost }));
    assert_eq!(refused, language::SEQUENCE_GONE);
    let lost = json!({ "table": ObjectId::Table(9_999) });
    assert_eq!(desk.refused("window.show", lost), language::TABLE_NOT_FOUND);
    let lost = json!({ "table": clip(graphic) });
    assert_eq!(
        desk.refused("window.show", lost),
        language::OBJECT_WRONG_KIND
    );
    assert_eq!(desk.state().place, there);
}

/// Программа увела человека на два места дальше: подпись говорит кто и куда, а один щелчок возвращает туда, где он работал.
#[test]
fn the_person_goes_back_by_one_click() {
    let mut desk = Desk::new();
    let graphic = folded(&mut desk);
    let table = people(&mut desk);
    desk.window().seek(3.0);
    let main = desk.state();
    let document = desk.app().document();
    let compound = document.clip(graphic).unwrap().compound().unwrap();
    let inside = Place {
        sequence: Sequence::Compound(compound.value()),
        ..main.place.clone()
    };
    desk.done("window.show", json!({ "place": inside }));
    assert!(desk.reads("Helper opened “Compound 1”"));
    desk.done("window.show", json!({ "table": table }));
    assert!(desk.reads("Helper opened “People”"));
    assert_eq!(desk.app().state.pointing.waiting(), 0);
    desk.window().click("Go back");
    let back = desk.state();
    assert_eq!((back.place, back.open.table), (main.place.clone(), None));
    assert_eq!(back.player.at, "3s", "плейхед не там, где его оставили");
    assert!(!desk.is_shown("Go back"));

    // Ушёл сам — возвращать некуда. Привела обратно программа — тоже.
    desk.done("window.show", json!({ "place": inside }));
    desk.app().open_sequence(SequenceId::Root);
    desk.window().settle();
    assert!(!desk.is_shown("Go back"));
    desk.done("window.show", json!({ "place": inside }));
    desk.done("window.show", json!({ "place": main.place }));
    assert!(!desk.is_shown("Go back"));
    // Просили показать то, что и так открыто: говорить не о чем.
    desk.done("window.show", json!({ "place": main.place }));
    assert!(desk.app().state.pointing.is_empty());
}

/// Таблицу открыла программа, и клавиши у неё те же, что после щелчка человека: вставленное ложится в ячейки, а не клипами в
/// монтаж под ней.
#[test]
fn paste_goes_into_the_table_on_the_screen() {
    let mut desk = Desk::new();
    let table = people(&mut desk);
    let first = desk.video(0);
    desk.app().state.select_clip(first);
    desk.window().harness.event(Event::Copy);
    desk.window().settle();
    assert!(desk.app().clipboard.is_some());
    let before = desk.app().document().clip_count();
    desk.done("window.show", json!({ "table": table }));
    assert_eq!(desk.state().open.table.as_ref(), Some(&table));
    assert_eq!(desk.app().state.input_zone(), EditorInputZone::Table);
    // Вставляют туда, где мышь: курсора в ячейках ещё нет.
    let harness = &mut desk.window().harness;
    let cell = harness.get_by_label("Cell 1:1").rect().center();
    harness.hover_at(cell);
    harness.event(Event::Paste("Name\tAge\nTwo\t7".to_owned()));
    desk.window().settle();
    let document = desk.app().document();
    assert_eq!(document.clip_count(), before, "клипы легли под таблицу");
    let sheet = document.tables().iter().next().unwrap().sheet();
    assert_eq!(sheet.rows()[0], ["Two", "7"]);
    // Таблица не названа — виден монтаж.
    desk.done("window.show", json!({}));
    assert_eq!(desk.state().open.table, None);
    assert_eq!(desk.app().state.input_zone(), EditorInputZone::Timeline);
}

/// Пока просьба ждала, человек вошёл в графику. Время и номера там другие, и просьба не исполнена ни там, ни тут.
#[test]
fn a_wish_about_the_place_he_left_is_not_done() {
    let mut desk = Desk::new();
    let graphic = folded(&mut desk);
    desk.window().seek(6.0);
    for (action, input) in [
        ("player.seek", json!({ "at": "1s" })),
        ("player.play", json!({ "from": "1s", "until": "2s" })),
        ("player.pause", json!({})),
        (
            "window.show",
            json!({ "place": Place::root(VariantId::MAIN) }),
        ),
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
        desk.app().open_sequence(SequenceId::Root);
        desk.window().settle();
    }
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

/// Вид графики и формат кадра — часть места: программа называет их, и окно их надевает.
#[test]
fn a_look_and_a_format_are_shown_by_the_place() {
    let mut desk = Desk::new();
    desk.run(EditorCommand::Frames(FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: String::new(),
    }));
    let tall = desk.state().place;
    assert!(tall.format.is_some(), "новый формат не надет");
    desk.done(
        "window.show",
        json!({ "place": Place::root(VariantId::MAIN) }),
    );
    assert_eq!(desk.app().controller.place().format, None);
    desk.done("window.show", json!({ "place": tall }));
    assert_eq!(desk.state().place, tall);

    let graphic = folded(&mut desk);
    let compound = desk.app().document().clip(graphic).unwrap().compound();
    desk.app().open_compound_clip(graphic);
    desk.window().settle();
    let edit = LookEdit::Add { like: None };
    desk.run(EditorCommand::Compound(CompoundEdit::Look {
        compound: compound.unwrap(),
        edit,
    }));
    let worn = desk.state().place;
    assert!(worn.look.is_some(), "новый вид не надет");
    let first = Place {
        look: None,
        ..worn.clone()
    };
    desk.done("window.show", json!({ "place": first }));
    assert!(desk.app().document().worn_look().is_none());
    desk.done("window.show", json!({ "place": worn }));
    assert_eq!(desk.state().place, worn);
    let mut lost = serde_json::to_value(&worn).unwrap();
    lost["look"] = json!("no-such-look");
    let refused = desk.refused("window.show", json!({ "place": lost }));
    assert_eq!(refused, language::LOOK_GONE);
    assert_eq!(desk.state().place, worn);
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
