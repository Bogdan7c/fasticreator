//! Кому сколько видно: что показывает спор, что остаётся от прежнего отказа, когда право забрали, и какие права нужны своему
//! коду, который видит документ целиком.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow, code, connector,
    desk::{Client, Desk, command, package},
    folder::Folder,
    rights,
};
use document::{
    editor::{Basis, Batch, CommandError, EditorCommand},
    model::{knowledge::Knowledge, project::Place as Spot, time::Time},
};
use kernel::*;
use protocol::*;
use serde_json::json;

/// Титр проекта. Его текст видит не всякий.
fn title(desk: &Desk) -> String {
    let titles = desk.owner().read("clip.list", json!({ "kind": "text" }));
    titles.unwrap().items[0]["clip"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn write(title: &str, text: &str) -> Vec<Command> {
    let input = json!({ "clip": title, "text": text });
    vec![command("title.write", input)]
}

/// Владелец и клиент переписали один титр, и клиент опоздал.
fn dispute(desk: &Desk, client: &Client, key: &str) -> Refusal {
    let title = title(desk);
    let seen = desk.revision();
    let secret = format!("secret {key}");
    let owner = desk.owner();
    owner
        .send(&format!("owner-{key}"), write(&title, &secret))
        .unwrap();
    let mine = package(key, seen, write(&title, "mine"));
    let refusal = client.edit(mine).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Conflict);
    assert_eq!(refusal.conflicts.len(), 1);
    refusal
}

fn values(refusal: &Refusal) -> [&Value; 3] {
    let conflict = &refusal.conflicts[0];
    [&conflict.base, &conflict.current, &conflict.proposed].map(|value| value.as_ref().unwrap())
}

/// Без права читать проект клиент узнаёт, что правка не легла и о каком объекте спор, но не что в документе и не кто его правил.
/// Без права на тексты он видит значения, но не их.
#[test]
fn a_dispute_shows_only_what_the_client_may_read() {
    let desk = Desk::new();
    let full = desk.editor("full");
    let told = dispute(&desk, &full, "full");
    assert!(told.conflicts[0].changed.as_ref().unwrap().by.is_some());
    assert_eq!(
        values(&told)[1],
        &json!({ "content.text.text": "secret full" })
    );

    let project = vec![allow(Right::ReadProject), allow(Right::EditDirectly)];
    let project = desk.join("project", project);
    let told = dispute(&desk, &project, "project");
    assert!(!format!("{told:?}").contains("secret"));
    assert!(told.conflicts[0].changed.as_ref().unwrap().by.is_some());

    let blind = desk.join("blind", vec![allow(Right::EditDirectly)]);
    let told = dispute(&desk, &blind, "blind");
    let hidden = json!({ "$hidden": "read_project" });
    assert_eq!(values(&told), [&hidden; 3]);
    let changed = told.conflicts[0].changed.as_ref().unwrap();
    assert_eq!((changed.by, &changed.operation), (None, &None));
    assert!(changed.at > Revision(1));
}

/// Право на тексты забрали. Прежний отказ с ними отвечает повтору, лежит в списке отказов и в непрочитанном событии, и ни в одном
/// из этих мест текстов больше нет.
#[test]
fn an_old_refusal_does_not_outlive_the_right() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    ann.listen(&[Topic::Clients]);
    let title = title(&desk);
    let seen = desk.revision();
    desk.owner().send("owner", write(&title, "secret")).unwrap();
    let edit = package("mine", seen, write(&title, "mine"));
    let first = ann.edit(edit.clone()).unwrap_err();
    assert_eq!(values(&first)[1], &json!({ "content.text.text": "secret" }));
    // Пока права прежние, прежний и ответ.
    assert_eq!(ann.edit(edit.clone()).unwrap_err(), first);
    assert_eq!(*ann.situation().refusals[0].refusal, first);

    let less = vec![
        allow(Right::ReadProject),
        allow(Right::EditDirectly),
        allow(Right::ReadTelemetry),
    ];
    let less = rights(less);
    desk.session
        .set_rights(desk.window, &connector("ann"), less)
        .unwrap();
    let again = ann.edit(edit.clone()).unwrap_err();
    assert_eq!(again.reason, first.reason);
    assert_eq!(values(&again), [&json!({ "$hidden": "read_content" }); 3]);
    let situation = ann.situation();
    assert_eq!(*situation.refusals[0].refusal, again);
    let heard = ann.news();
    let refused = heard.iter().find_map(|body| match body {
        EventBody::Refused { refusal } => Some(refusal),
        _ => None,
    });
    assert_eq!(**refused.unwrap(), again);
    // Владельцу, который видит всё, отказ чужого клиента показан целиком.
    let owner = desk.owner().situation();
    let of_ann = owner.participants.iter().find(|one| one.id == ann.id());
    assert_eq!(*of_ann.unwrap().refusals[0].refusal, first);

    desk.session
        .set_rights(desk.window, &connector("ann"), Rights::default())
        .unwrap();
    assert_eq!(code(ann.edit(edit)).0, RefusalCode::Forbidden);
}

/// Код внутри программы собирает правку, глядя на документ, и в ответ получает его снимки. Поэтому одного права править ему
/// мало: иначе помощник прочитал бы проект, который ему не показывали.
#[test]
fn own_code_edits_only_what_it_may_read() {
    let desk = Desk::new();
    let session = &desk.session;
    let add = |batch: &mut Batch| {
        let at = Time::from_ticks(705_600_000);
        batch.take(EditorCommand::AddMarker { at }).map(drop)
    };
    let all = [Right::EditDirectly, Right::ReadProject, Right::ReadContent];
    let package = Package::at(Spot::MAIN);
    for missing in all {
        let name = format!("without-{missing:?}");
        let held = all.into_iter().filter(|right| *right != missing);
        let helper = desk.join(&name, held.map(allow).collect());
        let link = helper.link;
        let by_kernel = |refused: Refused| match refused {
            Refused::ByKernel(refusal) => refusal.missing_right,
            other => panic!("{other:?}"),
        };
        let missing = Some(missing);
        assert_eq!(
            by_kernel(session.run(link, &package, add).unwrap_err()),
            missing
        );
        let at = Time::from_ticks(1_411_200_000);
        let marker = EditorCommand::AddMarker { at };
        let applied = session.apply(link, Spot::MAIN, marker).unwrap_err();
        assert_eq!(by_kernel(applied), missing);
        assert_eq!(session.undo(link).unwrap_err().missing_right, missing);
        let begun = session.begin_gesture(link, Spot::MAIN).unwrap_err();
        assert_eq!(begun.missing_right, missing);
    }

    // Жест держится на всех трёх сразу: забрали любое, и он снят.
    let helper = desk.join("helper", all.map(allow).to_vec());
    session.begin_gesture(helper.link, Spot::MAIN).unwrap();
    session.preview(helper.link, add).unwrap();
    let less = rights(vec![allow(Right::EditDirectly), allow(Right::ReadProject)]);
    session
        .set_rights(desk.window, &connector("helper"), less)
        .unwrap();
    let after = session.preview(helper.link, add);
    let no_gesture = Err(CommandError::NoGesture);
    let after = after.map(drop).map_err(|refused| match refused {
        Refused::ByDocument(cause) => cause,
        other => panic!("{other:?}"),
    });
    assert_eq!(after, no_gesture);
}

/// Команды своего кода пакет помнит сам. Код, который велит ему начать запоминать заново, мимо права на файл не пройдёт.
#[test]
fn own_code_cannot_hide_its_commands() {
    let desk = Desk::new();
    let held = [Right::EditDirectly, Right::ReadProject, Right::ReadContent];
    let helper = desk.join("helper", held.map(allow).to_vec());
    let folder = Folder::new("hidden");
    let path = folder.file("film.mp4", "film");
    let file = json!({ "name": "a.mp4", "path": path, "has_video": true, "duration": "1s" });
    let document = desk.document();
    let stage = operations::Stage {
        snapshot: &document,
        place: Spot::MAIN,
        variant: common::desk::MAIN,
        basis: Basis::AsShown(&Knowledge::default()),
    };
    let sent = [command("media.add", json!({ "file": file }))];
    let add = operations::perform(stage, &sent).unwrap().commands[0].clone();
    let hides = |batch: &mut Batch| {
        batch.take(add.clone())?;
        batch.keep_commands();
        let at = Time::from_ticks(705_600_000);
        batch.take(EditorCommand::AddMarker { at }).map(drop)
    };
    let package = Package::at(Spot::MAIN);
    let Err(Refused::ByKernel(refusal)) = desk.session.run(helper.link, &package, hides) else {
        panic!("файл добавлен без права на него");
    };
    assert_eq!(refusal.missing_right, Some(Right::ReadFiles));
    assert_eq!(desk.document(), document);
}
