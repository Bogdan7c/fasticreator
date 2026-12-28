//! Список читают страницами, а его тем временем меняют. Страницы — об одном и том же списке: ни одной строки не пропущено и ни
//! одной не прочитано дважды. А прочесть прежний нельзя — отказ велит начать сначала.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    branch::{object, only},
    code,
    desk::{Client, Desk, MAIN, clips, everything, fade, film, mark, opened, settings, turn},
};
use document::editor::HistoryLimits;
use kernel::*;
use protocol::*;
use serde_json::{Value, json};

/// Страница одного чтения по `most` строк. Версий клиент не называет: он только продолжает.
fn page(
    client: &Client,
    (variant, query): (VariantId, &str),
    state: DocumentState,
    (most, after): (u32, Option<String>),
) -> Result<PageOf, Refusal> {
    let answer = client.ask(Request::Read(Read {
        query: query.to_owned(),
        input: json!({}),
        place: Place::root(variant),
        state,
        at: None,
        page: Some(Page { most, after }),
    }));
    match answer {
        ServerMessage::Page { page, .. } => Ok(page),
        ServerMessage::Refused { refusal, .. } => Err(refusal),
        other => panic!("ждали страницы: {other:?}"),
    }
}

fn rows(page: &PageOf) -> Vec<Value> {
    page.items.as_array().unwrap().clone()
}

/// Читает всё по `most` строк, а после первой страницы делает `meanwhile`.
fn read_while(
    client: &Client,
    about: (VariantId, &str),
    most: u32,
    meanwhile: impl FnOnce(),
) -> Result<Vec<Value>, Refusal> {
    let confirmed = DocumentState::Confirmed;
    let first = page(client, about, confirmed, (most, None))?;
    let mut whole = rows(&first);
    let mut after = first.next;
    assert!(after.is_some(), "страниц не меньше двух");
    meanwhile();
    while after.is_some() {
        let next = page(client, about, confirmed, (most, after))?;
        whole.extend(rows(&next));
        after = next.next;
    }
    Ok(whole)
}

/// Пока читали сравнение, часть работы приняли: обе версии прежние, а начало ветки другое, и список короче. Смещение в нём
/// указало бы мимо.
#[test]
fn a_comparison_moved_by_an_acceptance_starts_over() {
    let desk = Desk::new();
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let clips = clips(&desk.document());
    let made = ann.branch("bright");
    let all: Vec<_> = clips.iter().map(|clip| fade(clip, 40.0)).collect();
    ann.send_in(made, "all", all).unwrap();
    let whole = ann.compare(made);
    let picked = object(&whole[0].unit.object.to_string());
    let moved = read_while(&ann, (made, "variant.compare"), 1, || {
        window.accept("take", &only(made, vec![picked])).unwrap();
    });
    let refusal = moved.unwrap_err();
    assert_eq!(refusal.field.as_deref(), Some("after"));
    assert_eq!(
        code(Err::<(), _>(refusal)),
        (RefusalCode::Conflict, reasons::PAGE_MOVED.to_owned())
    );
    // Сначала — и всё на месте, пока начало стоит.
    let again = read_while(&ann, (made, "variant.compare"), 1, || {}).unwrap();
    assert_eq!(again.len(), whole.len() - 1);
}

/// Обе ветки правят, начало стоит: продолжение — о тех же версиях, хотя клиент их не называл.
#[test]
fn a_comparison_goes_on_about_the_same_versions() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clips = clips(&desk.document());
    let made = ann.branch("bright");
    let all: Vec<_> = clips.iter().map(|clip| fade(clip, 40.0)).collect();
    ann.send_in(made, "all", all).unwrap();
    let whole = serde_json::to_value(ann.compare(made)).unwrap();
    let read = read_while(&ann, (made, "variant.compare"), 1, || {
        ann.send("ours", vec![turn(&clips[0], 9.0)]).unwrap();
        let back = vec![fade(&clips[0], 100.0), turn(&clips[1], 5.0)];
        ann.send_in(made, "more", back).unwrap();
    });
    assert_eq!(Value::Array(read.unwrap()), whole);
}

/// Список самого документа: между страницами убрали клип, который уже прочли. Остальные прочтут все.
#[test]
fn a_list_of_the_document_goes_on_from_its_version() {
    let desk = Desk::new();
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let clips = clips(&desk.document());
    let whole = ann.read("clip.list", json!({})).unwrap().items;
    let read = read_while(&ann, (MAIN, "clip.list"), 2, || {
        let gone = common::desk::command("clip.delete", json!({ "clips": [clips[0]] }));
        window.send("gone", vec![gone]).unwrap();
    });
    assert_eq!(Value::Array(read.unwrap()), whole);
    // Версию успели забыть — начинают сначала, а не продолжают по другой.
    let short = Settings {
        history: HistoryLimits {
            states: std::num::NonZeroUsize::new(2).unwrap(),
            ..settings().history
        },
        ..settings()
    };
    let desk = Desk::opening(opened(film()), short, |ports| ports);
    let ann = desk.editor("ann");
    let read = read_while(&ann, (MAIN, "clip.list"), 2, || {
        for at in 0..4 {
            let commands = vec![mark(f64::from(at))];
            ann.send(&format!("mark {at}"), commands).unwrap();
        }
    });
    assert_eq!(code(read).1, reasons::PAGE_MOVED);
}

/// Под рукой список меняется с каждым шагом, а прежний шаг не хранят.
#[test]
fn a_list_under_the_hand_starts_over_after_the_next_step() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clips = clips(&desk.document());
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![fade(&clips[0], 40.0)]).unwrap();
    let under_hand = DocumentState::WithMyPreview;
    let first = page(&ann, (MAIN, "clip.list"), under_hand, (2, None)).unwrap();
    let on = page(
        &ann,
        (MAIN, "clip.list"),
        under_hand,
        (2, first.next.clone()),
    )
    .unwrap();
    assert_eq!(rows(&on).len(), 2);
    ann.show(1, 2, vec![fade(&clips[0], 30.0)]).unwrap();
    let moved = page(&ann, (MAIN, "clip.list"), under_hand, (2, first.next));
    assert_eq!(code(moved).1, reasons::PAGE_MOVED);
}

/// История растёт сверху. Продолжают её от последней прочитанной правки, и новая прочитанного не сдвигает.
#[test]
fn history_goes_on_from_the_last_edit_read() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    for at in 0..5 {
        let commands = vec![mark(f64::from(at))];
        ann.send(&format!("mark {at}"), commands).unwrap();
    }
    let whole = ann.past(MAIN);
    let read = read_while(&ann, (MAIN, "history.list"), 2, || {
        ann.send("newer", vec![mark(9.0)]).unwrap();
    });
    let read: Vec<PastEdit> = serde_json::from_value(Value::Array(read.unwrap())).unwrap();
    assert_eq!(read, whole);
    // Прочитанную последней отменили и вернули: вышла она другой версией, и место потеряно. Гадать о нём не станут.
    let read = read_while(&ann, (MAIN, "history.list"), 1, || {
        ann.undo_in(MAIN, "undo").unwrap();
        ann.redo_in(MAIN, "redo").unwrap();
    });
    assert_eq!(code(read).1, reasons::PAGE_MOVED);
}

/// Ветку, которую уже прочли, убрали, и завели новую: остальных прочтут всех.
#[test]
fn the_list_of_branches_goes_on_from_the_last_one_read() {
    let desk = Desk::new();
    let ann = desk.join("ann", [everything(), vec![allow(Right::Merge)]].concat());
    let made = ["one", "two", "three"].map(|name| ann.branch(name));
    let mut latest = None;
    let read = read_while(&ann, (MAIN, "variant.list"), 2, || {
        ann.drop_branch("drop", made[0]).unwrap();
        latest = Some(ann.branch("four"));
    });
    let read: Vec<Variant> = serde_json::from_value(Value::Array(read.unwrap())).unwrap();
    let read: Vec<_> = read.iter().map(|own| own.id).collect();
    assert_eq!(read, [MAIN, made[0], made[1], made[2], latest.unwrap()]);
}

/// Продолжение, которого ядро не давало, — это ошибка в самой просьбе.
#[test]
fn a_made_up_continuation_is_refused() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let own = ann.branch("own");
    let queries = [
        (MAIN, "clip.list"),
        (MAIN, "history.list"),
        (MAIN, "variant.list"),
        (own, "variant.compare"),
    ];
    for about in queries {
        for after in ["", "second", "2:", ":2", "1:2:3:4:5"] {
            let after = Some(after.to_owned());
            let read = page(&ann, about, DocumentState::Confirmed, (2, after));
            let refusal = read.unwrap_err();
            assert_eq!(refusal.field.as_deref(), Some("after"), "{about:?}");
            let told = code(Err::<(), _>(refusal));
            let broken = operations::reasons::PAGE_BROKEN.to_owned();
            assert_eq!(told, (RefusalCode::Malformed, broken), "{about:?}");
        }
    }
}
