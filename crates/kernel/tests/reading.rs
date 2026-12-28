//! Чтения чужого клиента: что именно он видит, какой версии и чего видеть не должен.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow, code,
    desk::{Client, Desk, MAIN, clips, command, fade, mark, package},
    mirror::Mirror,
};
use document::editor::SaveTarget;
use kernel::*;
use protocol::*;
use serde_json::json;

/// Рукоятку держит любой поток, и копия стоит одного указателя.
#[test]
fn the_handle_goes_anywhere() {
    fn check<Handle: Clone + Send + Sync + 'static>() {}
    check::<Session>();
    check::<Host>();
    assert_eq!(size_of::<Session>(), size_of::<usize>());
}

fn list(at: Option<Revision>, page: Option<Page>) -> Request {
    Request::Read(Read {
        query: "marker.list".to_owned(),
        input: Value::Null,
        place: Place::root(MAIN),
        state: DocumentState::Confirmed,
        at,
        page,
    })
}

fn page(answer: ServerMessage) -> PageOf {
    match answer {
        ServerMessage::Page { page, .. } => page,
        other => panic!("ждали страницы: {other:?}"),
    }
}

/// Список листают по одной версии, пока другой его правит: ни пропуска, ни повтора. Без версии страница новее, и об этом
/// сказано.
#[test]
fn pages_of_one_version_make_one_list() {
    let desk = Desk::new();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let marks: Vec<Command> = (1..=7).map(|at| mark(f64::from(at))).collect();
    let made = ann.send("marks", marks).unwrap();
    let first = |after| Some(Page { most: 3, after });
    let mut seen = Vec::new();
    let mut after = None;
    for step in 0..3 {
        let read = page(ann.ask(list(Some(made.revision), first(after.clone()))));
        assert_eq!(read.revision, made.revision);
        let items = read.items.as_array().unwrap().iter();
        seen.extend(items.map(|item| item["marker"].as_str().unwrap().to_owned()));
        after = read.next;
        // Под рукой у читающего список уже другой.
        let object = &made.created[step].object;
        let delete = command("marker.delete", json!({ "marker": object }));
        bob.send(&format!("delete-{step}"), vec![delete]).unwrap();
        let now = page(ann.ask(list(None, None)));
        assert_eq!(now.revision, desk.revision());
        assert_eq!(now.items.as_array().unwrap().len(), 6 - step);
    }
    assert_eq!(after, None);
    let made: Vec<_> = made
        .created
        .iter()
        .map(|one| one.object.to_string())
        .collect();
    assert_eq!(seen, made);
}

/// Снимок и номер события взяты разом: события после него дают ровно то, чего в снимке нет.
#[test]
fn a_snapshot_continues_with_events() {
    let desk = Desk::new();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let clips = clips(&desk.document());
    ann.send("before", vec![fade(&clips[0], 10.0)]).unwrap();
    let mut copy = Mirror::read(&bob);
    ann.send("between", vec![fade(&clips[0], 20.0), mark(1.0)])
        .unwrap();
    // Подписался позже, чем читал, и всё равно ничего не пропустил.
    bob.listen_after(&[Topic::Document], Some(copy.up_to));
    ann.undo("undo", desk.revision()).unwrap();
    let heard = bob.hear();
    copy.follow(&bob, &heard).unwrap();
    // По каналу то же едет сообщениями, и последнее говорит, до какого места клиенту рассказано всё.
    let up_to = heard.told_up_to;
    let messages = heard.clone().into_messages();
    let events = heard.events.iter();
    let events = events.map(|event| ServerMessage::Event(Event::clone(event)));
    assert_eq!(messages[..messages.len() - 1], events.collect::<Vec<_>>());
    let last = messages.last().unwrap();
    assert!(
        matches!(last, ServerMessage::Told(told) if told.up_to == up_to),
        "{last:?}"
    );
    assert_eq!(copy.objects, Mirror::read(&bob).objects);
    assert_eq!(copy.revision, desk.revision());
    let read = bob
        .read("object.get", json!({ "object": clips[0] }))
        .unwrap();
    assert_eq!(read.items["look"]["opacity"], json!(10.0));
    assert!(read.event >= copy.up_to);
}

/// Без права на содержимое клиент видит устройство монтажа, но ни одного текста, названия и пути: ни в чтении, ни в событии.
#[test]
fn words_are_hidden_from_who_may_not_read_them() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let blind = desk.join("blind", vec![allow(Right::ReadProject)]);
    blind.listen(&[Topic::Document]);
    let titles = ann.read("clip.list", json!({ "kind": "text" })).unwrap();
    let title = titles.items[0]["clip"].clone();
    let write = command(
        "title.write",
        json!({ "clip": title.clone(), "text": "Secret words" }),
    );
    let edit = Edit {
        label: Some("Secret label".to_owned()),
        ..package("write", desk.revision(), vec![write])
    };
    ann.edit(edit).unwrap();
    let all = |client: &Client| -> String {
        let read = |query: &str, input| client.read(query, input).unwrap().items.to_string();
        let lists = ["track.list", "clip.list", "media.list", "project.get"];
        let lists = lists.map(|list| read(list, json!({}))).concat();
        lists + &read("object.get", json!({ "object": title }))
    };
    assert!(all(&ann).contains("Secret words"));
    let told = all(&blind);
    assert!(!told.contains("Secret"), "{told}");
    assert!(told.contains("$hidden"));
    let news = format!("{:?}", blind.news());
    assert!(
        news.contains("Edited") && !news.contains("Secret"),
        "{news}"
    );
    let nobody = desk.join("nobody", Vec::new());
    let refusal = nobody.read("project.get", json!({})).unwrap_err();
    assert_eq!(refusal.missing_right, Some(Right::ReadProject));
}

/// Чего нельзя прямо сейчас, сказано до попытки и теми же словами, что и отказ.
#[test]
fn availability_answers_for_this_object_now() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clips = clips(&desk.document());
    let ask = |client: &Client, object: &str| {
        let ask = Ask {
            place: Place::root(MAIN),
            operations: vec!["clip.delete".to_owned(), "no.such".to_owned()],
            objects: vec![object.parse().unwrap()],
            at: None,
        };
        match client.ask(Request::Availability(ask)) {
            ServerMessage::Availability { list, revision, .. } => {
                assert_eq!(revision, desk.revision());
                list
            }
            other => panic!("ждали доступности: {other:?}"),
        }
    };
    let free = ask(&ann, &clips[0]);
    assert_eq!(free["clip.delete"], Availability::Ready);
    let Availability::Refused(unknown) = &free["no.such"] else {
        panic!("такой операции нет");
    };
    assert_eq!(unknown.code, RefusalCode::UnknownOperation);
    let track = ann
        .read("object.get", json!({ "object": clips[0] }))
        .unwrap()
        .items["track"]
        .clone();
    let lock = command(
        "track.set_locked",
        json!({ "track": track, "locked": true }),
    );
    ann.send("lock", vec![lock]).unwrap();
    let Availability::Refused(locked) = &ask(&ann, &clips[0])["clip.delete"] else {
        panic!("дорожка заперта");
    };
    let delete = command("clip.delete", json!({ "clips": [clips[0]] }));
    let refusal = ann.send("delete", vec![delete]).unwrap_err();
    assert_eq!(
        (locked.code, &locked.reason),
        (refusal.code, &refusal.reason)
    );
}

/// Странные просьбы получают понятный отказ, а не ответ о другом.
#[test]
fn a_wrong_read_is_refused_by_its_name() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let now = desk.revision();
    let read = |state, at| ann.read_as("project.get", json!({}), state, at);
    let future = read(DocumentState::Confirmed, Some(Revision(now.0 + 9)));
    assert_eq!(code(future).1, reasons::REVISION_UNKNOWN);
    let mixed = read(DocumentState::Saved, Some(now));
    assert_eq!(code(mixed).1, reasons::REVISION_NOT_HERE);
    assert_eq!(
        code(ann.read("no.such", json!({}))).0,
        RefusalCode::UnknownOperation
    );
    let odd = ann.read("project.get", json!({ "odd": 1 }));
    assert_eq!(code(odd).0, RefusalCode::Malformed);
    // Просьба, которую это ядро не разобрало, доходит до него пустой и остаётся отказом.
    desk.session.disconnect(ann.link);
    let gone = ann.read("project.get", json!({}));
    assert_eq!(code(gone).0, RefusalCode::Forbidden);
}

/// Клиента встречают всем, что ему нужно для начала: какой проект, что можно и сколько.
#[test]
fn a_client_is_met_with_everything_it_needs() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let arrival = common::arrival("ann", common::guest("ann"));
    let joined = desk.session.connect(arrival).unwrap();
    let welcome = joined.welcome;
    assert_eq!(welcome.project, ann.situation().project);
    assert_eq!(welcome.grants, ann.situation().grants);
    assert_ne!(welcome.client, ann.id());
    assert_eq!(welcome.limits.commands_in_edit, 100);
    let (known, print) = desk.session.capabilities();
    assert_eq!(welcome.capabilities, print);
    let ServerMessage::Capabilities { list, .. } = ann.ask(Request::Capabilities) else {
        panic!("ждали списка");
    };
    assert_eq!(list, known);
    // У другого запуска той же программы отпечаток тот же: список незачем перечитывать.
    assert_eq!(Desk::new().session.capabilities().1, print);
}

/// Клиент прочитал прежнюю версию или ту, что лежит в файле, и подписался с места, которое назвало чтение. Все версии после неё
/// он узнаёт, ни одной не пропустив.
#[test]
fn a_subscription_from_an_old_reading_misses_nothing() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clips = clips(&desk.document());
    let mut made = vec![desk.revision()];
    for step in 0..6 {
        if step == 3 {
            let save = SaveTarget::OwnFile;
            let begin = desk.host.begin_save(save, Cause::kernel()).unwrap();
            // Пока файл писали, документ ушёл дальше.
            let ahead = vec![fade(&clips[1], 7.0)];
            made.push(ann.send("ahead", ahead).unwrap().revision);
            let written = std::time::SystemTime::UNIX_EPOCH;
            assert!(desk.host.complete_save(begin.ticket, written));
        }
        let commands = vec![fade(&clips[0], f64::from(step))];
        let edited = ann.send(&format!("edit-{step}"), commands).unwrap();
        made.push(edited.revision);
    }
    let follow = |page: PageOf| {
        let reader = desk.come("ann");
        reader.listen_after(&[Topic::Document], Some(page.event));
        let heard = reader.hear();
        assert_eq!(heard.gap, None);
        let versions = heard.events.iter().filter_map(|event| match event.body {
            EventBody::Edited { revision, .. } => Some(revision),
            _ => None,
        });
        let versions: Vec<_> = versions.collect();
        let after = made.iter().copied();
        let after: Vec<_> = after.filter(|own| *own > page.revision).collect();
        assert_eq!(versions, after, "после версии {:?}", page.revision);
        desk.session.disconnect(reader.link);
    };
    let read = |state, at| ann.read_as("clip.list", json!({}), state, at).unwrap();
    for at in &made {
        let page = read(DocumentState::Confirmed, Some(*at));
        assert_eq!(page.revision, *at);
        follow(page);
    }
    let saved = read(DocumentState::Saved, None);
    assert_eq!(saved.revision, made[3]);
    follow(saved);
    follow(read(DocumentState::Confirmed, None));
}
