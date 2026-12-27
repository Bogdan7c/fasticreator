//! Шаблон для примера `template.accept`: графика из одного титра.
//!
//! Записан он не текстом, а самой программой: так пример всегда в нынешнем формате файла.
use crate::{
    package::{Stage, perform},
    reads::{Shelf, answer},
};
use document::{
    editor::Basis,
    model::{
        knowledge::Knowledge,
        project::{Place, Project},
        settings::ProjectSettings,
    },
};
use protocol::{Command, ObjectId, VariantId};
use serde_json::{Value, json};

fn commands() -> [Command; 2] {
    let command = |op: &str, name: &str, input| Command {
        op: op.to_owned(),
        input,
        created_as: Some(name.to_owned()),
    };
    let title = json!({
        "content": { "text": { "text": "Гость" } },
        "timeline": { "start": "0s", "end": "3s" },
    });
    let clips = json!([{ "$created": "title" }]);
    [
        command("clip.connect", "title", json!({ "new": title })),
        command("graphic.fold", "graphic", json!({ "clips": clips })),
    ]
}

/// Собирает графику в пустом проекте и записывает её. Собраться она обязана: это сверяет тест, который исполняет
/// примеры.
fn recorded() -> Option<Value> {
    let empty = Project::new(ProjectSettings::default());
    let knowledge = Knowledge::default();
    let place = Place::MAIN;
    let stage = Stage {
        snapshot: &empty,
        place,
        variant: VariantId(1),
        basis: Basis::Final(&knowledge),
    };
    let done = perform(stage, &commands()).ok()?;
    let mut created = done.report.created.iter().map(|named| &named.object);
    let clip = created.rfind(|object| matches!(object, ObjectId::Clip(_)))?;
    let shelf = Shelf {
        document: &done.document,
        knowledge: &knowledge,
        place,
    };
    let template = answer(shelf, "template.get", &json!({ "clip": clip }), None).ok()?;
    template.items.pointer("/parcel/file").cloned()
}

pub(super) fn record() -> Value {
    recorded().unwrap_or(Value::Null)
}
