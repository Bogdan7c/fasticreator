//! Код эффекта читается у всего, у чего он есть: у правки, у перехода и у эффекта, которого программа не поняла. Прочитанное
//! годится, чтобы вернуть его обратно.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Demo, command, read, run};
use document::project_file::{ProjectRecord, decode, encode};
use serde_json::{Value, json};

fn code_of(project: &document::model::project::Project, effect: &str) -> Value {
    read(project, "effect.code", &json!({ "effect": effect }))
}

/// Тот же код под своим именем.
fn renamed(mut code: Value) -> Value {
    let description = code["description"].as_str().unwrap();
    let renamed = description.replace("cross_dissolve", "my_dissolve");
    assert_ne!(renamed, description);
    code["description"] = json!(renamed);
    code
}

#[test]
fn an_own_transition_gives_its_code_back() {
    let demo = Demo::new();
    let transition = demo.cast(json!("transition:1"));
    let name = transition.as_str().unwrap();
    let code = renamed(code_of(&demo.project, name));
    let input = json!({ "transition": name, "kind": { "own": { "code": code } } });
    let done = run(&demo.project, &[command("transition.set_kind", input)]).unwrap();
    assert_eq!(code_of(&done.document, name), code);
}

/// Код от более новой программы здесь не собрать, но он не пропадает: его видно, и файл его хранит.
#[test]
fn a_code_from_the_future_is_kept_and_read() {
    let demo = Demo::new();
    let transition = demo.cast(json!("transition:1"));
    let mut code = renamed(code_of(&demo.project, transition.as_str().unwrap()));
    let description = code["description"].as_str().unwrap().to_owned();
    code["description"] = json!(description.replace("format_version = 1", "format_version = 99"));
    let kind =
        json!({ "unknown": { "provider": "fasticut", "name": "my_dissolve", "code": code } });
    let input = json!({ "clip": demo.cast(json!("clip:1")), "kind": kind });
    let done = run(&demo.project, &[command("effect.add", input)]).unwrap();
    let effects = done
        .report
        .created
        .iter()
        .map(|named| named.object.to_string());
    let effect = effects
        .into_iter()
        .find(|name| name.starts_with("effect:"))
        .unwrap();
    assert_eq!(code_of(&done.document, &effect), code);
    let file = encode(ProjectRecord::excerpt(&done.document)).unwrap();
    let opened = decode(&file).unwrap();
    assert_eq!(code_of(&opened, &effect), code);
    let whole = |project| read(project, "object.get", &json!({ "object": effect }));
    assert_eq!(whole(&opened), whole(&done.document));
}
