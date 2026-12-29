//! Описание, по которому пишут клиента: все причины отказа названы и объяснены, а настоящие сообщения подходят под свою схему.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::desk::{Client, Desk, clips, fade, mark, package};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::collections::BTreeMap;

/// Клиент узнаёт причины у самого ядра: и причины ядра, и причины документа с языком. Одного имени на две причины не бывает.
#[test]
fn every_reason_is_explained() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let answer = ann.ask(Request::Capabilities);
    let ServerMessage::Capabilities { reasons: told, .. } = answer else {
        panic!("ждали списка: {answer:?}");
    };
    let own = reasons::ALL.iter().chain(operations::reasons::ALL);
    let own: Vec<_> = own.map(|own| (own.name, own.meaning)).collect();
    let named: BTreeMap<_, _> = own.iter().copied().collect();
    assert_eq!(named.len(), own.len(), "у двух причин одно имя");
    let told: BTreeMap<_, _> = told
        .iter()
        .map(|(name, meaning)| (&**name, &**meaning))
        .collect();
    assert_eq!(told, named);
    for (name, meaning) in told {
        assert!(
            name.contains('.') && meaning.ends_with('.'),
            "{name}: {meaning}"
        );
    }
    assert!(named.contains_key(reasons::CONNECTION_CLOSED));
    assert!(named.contains_key(operations::reasons::PACKAGE_EMPTY));
}

/// Отказы, которые клиент встречает на деле, все есть в словаре.
#[test]
fn met_refusals_are_in_the_dictionary() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let known = reasons::dictionary();
    let clips = clips(&desk.document());
    let stale = desk.revision();
    ann.send("first", vec![fade(&clips[0], 5.0)]).unwrap();
    let met = [
        ann.edit(package("first", stale, vec![mark(0.5)])).map(drop),
        ann.send("gone", vec![fade("clip:999", 5.0)]).map(drop),
        ann.undo("undo", Revision(99)).map(drop),
        ann.commit(5, 1, "commit").map(drop),
        ann.act("act", "project.save", json!({})).map(drop),
        ann.act("job", "job.cancel", json!({ "job": 9 })).map(drop),
        ann.read("no.such", json!({})).map(drop),
    ];
    for refusal in met.map(Result::unwrap_err) {
        if let Some(reason) = &refusal.reason {
            assert!(known.contains_key(&**reason), "{refusal:?}");
        }
    }
}

/// Проверяет ответ по схеме: только то, чем пользуются наши типы. Возвращает место, которое не подошло.
fn misfit(schema: &Value, defs: &Value, value: &Value) -> Option<String> {
    if let Some(name) = schema["$ref"].as_str() {
        let name = name.strip_prefix("#/$defs/").unwrap();
        if let Some(why) = misfit(&defs[name], defs, value) {
            return Some(format!("{name} < {why}"));
        }
    }
    let fits = |schemas: &Value| {
        let mut schemas = schemas.as_array().unwrap().iter();
        schemas.any(|schema| misfit(schema, defs, value).is_none())
    };
    for choice in ["oneOf", "anyOf"] {
        if schema[choice].is_array() && !fits(&schema[choice]) {
            return Some(format!("{choice}: {value}"));
        }
    }
    if schema.get("const").is_some_and(|only| only != value) {
        return Some(format!("const: {value}"));
    }
    let is_known = |known: &Value| known.as_array().unwrap().contains(value);
    if schema.get("enum").is_some_and(|known| !is_known(known)) {
        return Some(format!("enum: {value}"));
    }
    let required = schema["required"].as_array().into_iter().flatten();
    for name in required {
        if value.get(name.as_str().unwrap()).is_none() {
            return Some(format!("нет {name}: {value}"));
        }
    }
    let properties = schema["properties"].as_object().into_iter().flatten();
    let mut inside = properties.filter_map(|(name, schema)| {
        let part = value.get(name)?;
        misfit(schema, defs, part).map(|why| format!("{name}.{why}"))
    });
    if let Some(why) = inside.next() {
        return Some(why);
    }
    let items = value.as_array().into_iter().flatten();
    let mut items = items.filter_map(|item| {
        let schema = schema.get("items").filter(|items| items.is_object())?;
        misfit(schema, defs, item)
    });
    items.next()
}

/// Просьбы и ответы живой сессии подходят под описание, которое лежит в репозитории. Новое обязательное поле в нём есть.
#[test]
fn live_messages_fit_the_described_shape() {
    let schema = protocol::schema();
    let check = |side: &str, message: &Value| {
        let schema = &schema[side];
        assert_eq!(misfit(schema, &schema["$defs"], message), None);
    };
    let desk = Desk::new();
    let ann = desk.editor("ann");
    ann.listen(&common::EVERY_TOPIC);
    let clips = clips(&desk.document());
    let place = Place::root(common::desk::MAIN);
    let act = |action: &str| {
        Request::Act(Action {
            operation: common::operation(action),
            seen: Some(EventNumber(0)),
            action: action.to_owned(),
            input: json!({ "job": 1 }),
        })
    };
    let begin = Request::Gesture(GestureStep::Begin {
        gesture: GestureId(1),
        expected: desk.revision(),
        place: place.clone(),
    });
    let stale = package("stale", desk.revision(), vec![fade(&clips[0], 6.0)]);
    let requests = vec![
        begin,
        Request::Edit(package("own", desk.revision(), vec![fade(&clips[0], 5.0)])),
        Request::Capabilities,
        Request::Situation,
        act("job.cancel"),
        act("project.save"),
    ];
    let bob = desk.editor("bob");
    let ask = |client: &Client, request: Request| {
        let id = RequestId(1);
        let sent = ClientMessage::Request {
            id,
            request: Box::new(request.clone()),
        };
        check("to_kernel", &serde_json::to_value(sent).unwrap());
        let answer = desk.session.handle(client.link, id, request);
        check("to_client", &serde_json::to_value(answer).unwrap());
    };
    for request in requests {
        ask(&ann, request);
    }
    ask(&bob, Request::Edit(stale));
    for message in ann.hear().into_messages() {
        check("to_client", &serde_json::to_value(message).unwrap());
    }
    // Проверка чего-то стоит, только если неподходящее она замечает.
    let to_kernel = &schema["to_kernel"];
    let mut sent = json!({
        "type": "request", "id": 1, "do": "act", "operation": "a", "seen": 3, "action": "b"
    });
    assert_eq!(misfit(to_kernel, &to_kernel["$defs"], &sent), None);
    sent.as_object_mut().unwrap().remove("operation");
    assert!(misfit(to_kernel, &to_kernel["$defs"], &sent).is_some());
}
