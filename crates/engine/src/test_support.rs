//! Общие средства проверок: всё от документа и то, что знает о движке.
pub use document::test_support::*;

use crate::{
    editor::Basis,
    model::{
        knowledge::Knowledge,
        project::{Place, Project},
    },
};
use operations::{Performed, Stage, perform};
use protocol::{Command, VariantId};

/// Проект после этих команд языка операций, записанных как в журнале: `[{"op": …, "input": …}]`.
#[expect(clippy::unwrap_used, clippy::panic, reason = "это часть тестов")]
pub fn performed(project: &Project, commands: serde_json::Value) -> Performed {
    let commands: Vec<Command> = serde_json::from_value(commands).unwrap();
    let knowledge = Knowledge::default();
    let stage = Stage {
        snapshot: project,
        place: Place::MAIN,
        variant: VariantId(1),
        basis: Basis::Final(&knowledge),
    };
    perform(stage, &commands).unwrap_or_else(|refusal| panic!("{refusal:?}"))
}

/// Число ручки эффекта, который дошёл до движка.
#[expect(clippy::panic, reason = "это часть тестов")]
pub fn engine_knob(effect: &media_engine::timeline::VideoEffect, name: &str) -> f32 {
    let media_engine::timeline::VideoEffect::Catalog { settings, .. } = effect else {
        panic!("ожидался эффект каталога: {effect:?}");
    };
    let value = settings.value(knob(name)).and_then(|value| value.number());
    value.unwrap_or_else(|| panic!("нет числа {name}: {effect:?}"))
}
