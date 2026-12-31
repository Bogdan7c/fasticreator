//! Список веток: завести, назвать, показать, убрать. Правка одной не видна в другой, а номера объектов у них не повторяются.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    branch::package_in,
    code,
    desk::{Client, Desk, MAIN, clips, fade, film, mark, opened, session_limits, settings, turn},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::Arc;

fn two() -> (Desk, Client, Client, Vec<String>) {
    let desk = Desk::new();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let clips = clips(&desk.document());
    (desk, ann, bob, clips)
}

#[test]
fn a_branch_lives_its_own_life() {
    let (desk, ann, bob, clips) = two();
    let was = ann.opacity(&clips[0]);
    bob.listen(&[Topic::Document]);
    let made = ann.make("make", "Bright").unwrap();
    assert_eq!(made.name.as_deref(), Some("Bright"));
    assert_eq!((made.parent, made.is_yours), (Some(MAIN), true));
    assert_eq!(made.made_by, Some(common::connector("ann")));
    assert!(
        made.revision > desk.owner().revision(),
        "номер версии новый"
    );
    let made = made.id;
    let change = VariantChange::Made;
    assert_eq!(
        bob.news(),
        [
            EventBody::VariantsChanged {
                variant: made,
                change
            },
            EventBody::Unsaved {
                variant: made,
                revision: ann.revision_of(made)
            }
        ]
    );

    ann.send_in(made, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let EventBody::Edited { variant, .. } = &bob.news()[0] else {
        panic!("ждали правки ветки");
    };
    assert_eq!(*variant, made);
    assert_eq!(ann.opacity_in(made, &clips[0]), 40.0);
    assert_eq!(ann.opacity(&clips[0]), was, "главная ничего не заметила");
    // Отмена у каждой ветки своя, хотя клиент один.
    ann.send("turn", vec![turn(&clips[0], 15.0)]).unwrap();
    ann.undo_in(made, "undo").unwrap();
    assert_eq!(ann.opacity_in(made, &clips[0]), was);
    assert_eq!(ann.look_in(MAIN, &clips[0])["rotation"], json!(15.0));
    assert_eq!(ann.look_in(made, &clips[0])["rotation"], json!(0.0));
}

/// Созданное в разных ветках носит разные номера: принятое потом не наступит на чужое.
#[test]
fn numbers_are_never_given_twice() {
    let (_, ann, bob, _) = two();
    let (first, second) = (ann.branch("one"), bob.branch("two"));
    let made = |client: &Client, variant, key, at| {
        let done = client.send_in(variant, key, vec![mark(at)]).unwrap();
        done.created[0].object.clone()
    };
    let mut all = vec![
        made(&ann, first, "a", 1.0),
        made(&bob, second, "b", 1.0),
        made(&ann, MAIN, "c", 1.0),
        made(&ann, first, "d", 2.0),
    ];
    let count = all.len();
    all.sort_by_key(ToString::to_string);
    all.dedup();
    assert_eq!(all.len(), count, "{all:?}");
}

/// Ветку заводят и от прежней версии. Версии чужой ветки или ещё не бывшей у неё нет.
#[test]
fn a_branch_grows_from_a_named_version() {
    let (desk, ann, _, clips) = two();
    let was = ann.opacity(&clips[0]);
    let start = ann.revision();
    ann.send("fade", vec![fade(&clips[0], 40.0)]).unwrap();
    let input = json!({ "name": "Before", "at": start });
    let before = ann.make_as("before", input).unwrap().id;
    assert_eq!(ann.opacity_in(before, &clips[0]), was);
    let input = json!({ "name": "Child", "parent": before });
    let child = ann.make_as("child", input).unwrap();
    assert_eq!(child.parent, Some(before));
    let later = Revision(desk.revision().0 + 1);
    for at in [later, child.revision] {
        let input = json!({ "name": "Never", "at": at });
        let refused = ann.make_as(&format!("never {at}"), input);
        assert_eq!(code(refused).1, reasons::REVISION_UNKNOWN);
    }
    // Окну версий не хранят, но его собственная история у него есть.
    let alone = Desk::new();
    let window = alone.owner();
    let first = window.send("one", vec![fade(&clips[0], 30.0)]).unwrap();
    window.send("two", vec![fade(&clips[0], 20.0)]).unwrap();
    let input = json!({ "name": "Then", "at": first.revision });
    let then = window.make_as("then", input).unwrap().id;
    assert_eq!(window.opacity_in(then, &clips[0]), 30.0);
}

#[test]
fn names_are_checked_and_changed() {
    let (_, ann, bob, _) = two();
    let long = "n".repeat(129);
    for (at, name) in ["", "   ", "a\nb", &long].into_iter().enumerate() {
        let refused = code(ann.make(&format!("bad {at}"), name));
        assert_eq!(refused.1, reasons::VARIANT_NAME, "{name:?}");
    }
    let made = ann.make("make", "  Bright  ").unwrap();
    assert_eq!(made.name.as_deref(), Some("Bright"));
    let rename = |key, variant: VariantId| {
        // Ветки, которой нет, и читать нечего: версию называют любую.
        let at = match ann.list().iter().find(|own| own.id == variant) {
            Some(own) => own.revision,
            None => Revision(0),
        };
        let input = json!({ "variant": variant, "name": "Dark", "at": at });
        ann.act(key, "variant.rename", input)
    };
    bob.listen(&[Topic::Document]);
    rename("rename", made.id).unwrap();
    let EventBody::VariantsChanged { change, .. } = bob.news()[0] else {
        panic!("ждали нового имени");
    };
    assert_eq!(change, VariantChange::Renamed);
    let names: Vec<_> = ann.list().into_iter().map(|one| one.name).collect();
    assert_eq!(names, [None, Some("Dark".to_owned())]);
    assert_eq!(code(rename("main", MAIN)).1, reasons::VARIANT_IS_MAIN);
    let gone = code(rename("nobody", VariantId(9)));
    assert_eq!(gone.1, reasons::VARIANT_NOT_FOUND);
}

/// Повтор просьбы второй ветки не заводит, даже после обрыва.
#[test]
fn a_repeated_request_makes_one_branch() {
    let (desk, ann, _, _) = two();
    let made = ann.make("make", "Bright").unwrap();
    let back = ann.comes_back("ann");
    assert_eq!(back.make("make", "Bright").unwrap(), made);
    assert_eq!(back.list().len(), 2);
    let refused = code(back.make("make", "Other"));
    assert_eq!(refused.0, RefusalCode::OperationMismatch);
    drop(desk);
}

#[test]
fn there_are_only_so_many_branches() {
    let settings = Settings {
        session: SessionLimits {
            variants: 2,
            ..session_limits()
        },
        ..settings()
    };
    let desk = Desk::with(film(), settings, Arc::new(NothingHere));
    let ann = desk.editor("ann");
    let first = ann.branch("one");
    ann.branch("two");
    assert_eq!(code(ann.make("three", "3")).1, reasons::TOO_MANY_VARIANTS);
    ann.drop_branch("drop", first).unwrap();
    // Номер убранной ветки не возвращается: по нему помнят прежние ответы и права.
    assert_eq!(ann.branch("four"), VariantId(4));
}

/// Кто какую ветку показывает — его дело. Правка с названной веткой идёт туда, куда послали.
/// Сколько из восьми шагов владельца помнит главная, когда на прошлое отпущено столько памяти и рядом столько веток.
fn steps_remembered(bytes: usize, branches: usize) -> usize {
    let mut tight = settings();
    tight.history.bytes = bytes;
    let desk = Desk::on(film(), tight, |ports| ports);
    let (owner, ann) = (desk.owner(), desk.editor("ann"));
    for number in 0..8 {
        let at = mark(f64::from(number) + 1.0);
        owner.send(&format!("mark-{number}"), vec![at]).unwrap();
    }
    for number in 0..branches {
        ann.branch(&format!("branch-{number}"));
    }
    owner.past(MAIN).len()
}

/// Память на отмену у проекта одна, но сколько бы веток помощник ни завёл, половина её остаётся главной.
#[test]
fn many_branches_do_not_take_the_undo_of_the_main_one() {
    let mut sizes = (8..30).map(|power| 1_usize << power);
    let enough = sizes.find(|bytes| steps_remembered(*bytes, 0) == 8);
    let enough = enough.unwrap();
    assert!(
        steps_remembered(enough / 2, 0) < 8,
        "предел и вправду тесен"
    );
    assert_eq!(steps_remembered(enough * 2, 15), 8);
}

#[test]
fn every_client_shows_what_it_wants() {
    let (desk, ann, bob, clips) = two();
    let made = ann.branch("one");
    ann.choose("look", made).unwrap();
    assert_eq!(ann.situation().variant, made);
    assert_eq!(ann.situation().revision, ann.revision_of(made));
    assert_eq!(bob.situation().variant, MAIN);
    let chosen = |client: &Client| {
        let list = client.list();
        list.into_iter().find(|one| one.is_chosen).unwrap().id
    };
    assert_eq!((chosen(&ann), chosen(&bob)), (made, MAIN));
    // Окно правит то, что показывает.
    let window = desk.window;
    let was = ann.opacity(&clips[0]);
    desk.session.choose_variant(window, made).unwrap();
    let view = desk.session.view(window).unwrap();
    assert_eq!(
        (view.variant, view.version()),
        (made, ann.revision_of(made))
    );
    let clip = document::model::ids::ClipId::from_value(clips[0][5..].parse().unwrap());
    let mut style = view.confirmed.clip(clip).unwrap().style().clone();
    style.opacity = 50.0;
    let command = document::editor::EditorCommand::SetClipStyle { clip, style };
    desk.session
        .apply(window, document::model::project::Place::MAIN, command)
        .unwrap();
    assert_eq!(ann.opacity_in(made, &clips[0]), 50.0);
    assert_eq!(ann.opacity(&clips[0]), was);
    desk.session.undo(window).unwrap();
    assert_eq!(ann.opacity_in(made, &clips[0]), was);
}

/// Вместе с веткой кончается всё, что на ней держалось. Кто её показывал, видит родителя, а чужие ветки целы.
#[test]
fn a_removed_branch_takes_its_gestures_and_leases_along() {
    let desk = Desk::on(film(), settings(), |ports| Ports {
        resources: Arc::new(common::program::Frames::default()),
        ..ports
    });
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let clips = clips(&desk.document());
    let made = ann.branch("one");
    ann.choose("look", made).unwrap();
    ann.listen(&[Topic::Document, Topic::Jobs]);
    ann.news();
    let begin = GestureStep::Begin {
        gesture: GestureId(1),
        expected: ann.revision_of(made),
        place: Place::root(made),
    };
    ann.gesture(begin).unwrap();
    ann.show(1, 1, vec![fade(&clips[0], 10.0)]).unwrap();
    let lease = |client: &Client, variant| {
        let input = json!({ "bytes": 16, "keep_for": 1_000_000 });
        let answer = client.ask(Request::Acquire {
            resource: "frame".to_owned(),
            input,
            place: Place::root(variant),
        });
        match answer {
            ServerMessage::Lease { lease, .. } => Ok(lease.id),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("ждали кадра: {other:?}"),
        }
    };
    let (own, main) = (lease(&bob, made).unwrap(), lease(&bob, MAIN).unwrap());
    let mut order = JobOrder::new("render", Priority::Background);
    order.input = Some(JobInput {
        variant: made,
        revision: ann.revision_of(made),
    });
    let job = desk.host.order_job(order).unwrap();
    ann.drop_branch("drop", made).unwrap();
    assert_eq!(ann.situation().variant, MAIN);
    assert_eq!(ann.situation().gesture, None);
    let lost = ann.commit(1, 1, "late").unwrap_err();
    assert_eq!(lost.reason.as_deref(), Some(reasons::GESTURE_LOST));
    assert!(desk.session.resource(bob.link, own).is_err());
    assert!(desk.session.resource(bob.link, main).is_ok());
    let job = desk.session.job(desk.window, job).unwrap();
    assert!(matches!(job.state, JobState::Failed { .. }), "{job:?}");
    let news = ann.news();
    let gone = EventBody::VariantsChanged {
        variant: made,
        change: VariantChange::Removed,
    };
    assert!(news.contains(&gone), "{news:?}");
    // Дальше такой ветки нет ни для кого: ни для чтения, ни для правки, ни для кадра.
    let refused = [
        code(ann.read_in(made, "project.get", json!({}))),
        code(ann.edit(package_in(made, "late edit", Revision(1), vec![mark(1.0)]))),
        code(lease(&bob, made)),
    ];
    for refused in refused {
        assert_eq!(refused.1, reasons::VARIANT_NOT_FOUND);
    }
    // Повтор прежней просьбы получает прежний ответ, хотя ветки уже нет.
    assert_eq!(ann.make("one", "one").unwrap().id, made);
}

fn own_marker() -> document::editor::EditorCommand {
    let at = document::model::time::Time::from_ticks(35_280_000);
    document::editor::EditorCommand::AddMarker { at }
}

/// Помощник убрал свою ветку, пока на неё смотрел человек. Нажатое им в этот миг не ложится молча в главную: сперва окно видит,
/// где оказалось.
#[test]
fn an_edit_aimed_at_a_removed_branch_does_not_land_in_another() {
    const PLACE: document::model::project::Place = document::model::project::Place::MAIN;
    let (desk, ann, _, _) = two();
    let (session, window) = (&desk.session, desk.window);
    let middle = ann.branch("middle");
    let input = json!({ "name": "Top", "parent": middle });
    let top = ann.make_as("top", input).unwrap().id;
    session.choose_variant(window, top).unwrap();
    session.view(window).unwrap();
    session.apply(window, PLACE, own_marker()).unwrap();
    ann.drop_branch("drop top", top).unwrap();
    ann.drop_branch("drop middle", middle).unwrap();
    let before = desk.revision();
    let Err(Refused::ByKernel(refused)) = session.apply(window, PLACE, own_marker()) else {
        panic!("правка легла не туда");
    };
    assert_eq!(refused.reason.as_deref(), Some(reasons::VARIANT_NOT_FOUND));
    assert_eq!(code(session.undo(window)).1, reasons::VARIANT_NOT_FOUND);
    let begun = session.begin_gesture(window, PLACE);
    assert_eq!(code(begun).1, reasons::VARIANT_NOT_FOUND);
    assert_eq!(desk.revision(), before);
    // Взглянуло — и правит то, что видит.
    assert_eq!(session.view(window).unwrap().variant, MAIN);
    session.apply(window, PLACE, own_marker()).unwrap();
    assert!(desk.revision() > before);
}

/// Ветку, в которой рука человека ведёт вещь, не убирает никто: осиротевшая рука правила бы другую.
#[test]
fn a_branch_waits_for_the_hand_of_the_owner() {
    const PLACE: document::model::project::Place = document::model::project::Place::MAIN;
    let (desk, ann, _, _) = two();
    let (session, window) = (&desk.session, desk.window);
    let made = ann.branch("one");
    session.choose_variant(window, made).unwrap();
    session.view(window).unwrap();
    session.begin_gesture(window, PLACE).unwrap();
    let busy = (RefusalCode::Busy, reasons::VARIANT_IN_HAND.to_owned());
    assert_eq!(code(ann.drop_branch("drop", made)), busy);
    let wanted = RemoveVariant {
        variant: made,
        at: ann.seen_now(made),
        into_at: None,
    };
    assert_eq!(code(session.remove_variant(window, wanted)), busy);
    session.commit_gesture(window).unwrap();
    // «Занято» не запоминают: тот же ключ теперь проходит.
    ann.drop_branch("drop", made).unwrap();
}

/// Два окна одного человека: что показывают в одном, второе не трогает.
#[test]
fn a_window_keeps_editing_the_branch_it_sees() {
    const PLACE: document::model::project::Place = document::model::project::Place::MAIN;
    let (desk, ann, _, _) = two();
    let (session, first) = (&desk.session, desk.window);
    let second = common::arrival("Second window", Standing::Owner);
    let second = session.connect(second).unwrap().link;
    let made = ann.branch("one");
    assert_eq!(session.view(second).unwrap().variant, MAIN);
    session.choose_variant(first, made).unwrap();
    session.apply(second, PLACE, own_marker()).unwrap();
    assert_eq!(session.view(second).unwrap().variant, MAIN);
    let markers = |variant| {
        let view = session.view_in(first, variant).unwrap();
        view.confirmed.markers().len()
    };
    assert_eq!(markers(MAIN), markers(made) + 1);
}

#[test]
fn the_main_branch_and_a_parent_stay() {
    let (_, ann, _, _) = two();
    let parent = ann.branch("one");
    let input = json!({ "name": "Child", "parent": parent });
    let child = ann.make_as("child", input).unwrap().id;
    let refused = code(ann.drop_branch("main", MAIN));
    assert_eq!(refused.1, reasons::VARIANT_IS_MAIN);
    let refused = ann.drop_branch("parent", parent).unwrap_err();
    assert_eq!(
        refused.reason.as_deref(),
        Some(reasons::VARIANT_HAS_CHILDREN)
    );
    assert_eq!(refused.details["variant"], json!(child));
    ann.drop_branch("the child", child).unwrap();
    ann.drop_branch("now the parent", parent).unwrap();
}

/// Другой проект — другие ветки. Прежние номера в нём ничего не значат.
#[test]
fn another_project_has_its_own_branches() {
    let (desk, ann, _, _) = two();
    let made = ann.branch("one");
    ann.choose("look", made).unwrap();
    desk.host.open(opened(film())).unwrap();
    assert_eq!(ann.list().len(), 1);
    assert_eq!(ann.situation().variant, MAIN);
    let refused = code(ann.read_in(made, "project.get", json!({})));
    assert_eq!(refused.1, reasons::VARIANT_NOT_FOUND);
    let late = ann.edit(package_in(MAIN, "late", Revision(1), vec![mark(1.0)]));
    assert_eq!(code(late).1, reasons::PROJECT_REPLACED);
}

/// Человек, который только смотрит, веток не заводит и не убирает, но видит их.
#[test]
fn a_reader_sees_branches_and_changes_nothing() {
    let (desk, ann, _, _) = two();
    let made = ann.branch("one");
    let reader = desk.join("reader", vec![allow(Right::ReadProject)]);
    let list = reader.list();
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].name, None, "права на названия у него нет");
    assert!(!list[1].is_yours);
    for refused in [
        code(reader.make("make", "Mine")),
        code(reader.drop_branch("drop", made)),
        code(reader.accept("take", &common::branch::everything_of(made))),
    ] {
        assert_eq!(refused.0, RefusalCode::Forbidden);
    }
    reader.choose("look", made).unwrap();
    assert_eq!(reader.situation().variant, made);
}
