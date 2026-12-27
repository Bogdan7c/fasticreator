//! Несколько команд одной операцией.
use super::{Operation, operations};
use crate::{
    fault::Fault,
    wire::{Around, Wire},
};
use document::editor::EditorCommand;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Команда внутри группы: имя операции и её вход.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nested {
    pub op: String,
    #[serde(default)]
    pub input: Value,
}

impl Wire for Nested {
    type Model = EditorCommand;

    fn read(self, around: &Around<'_>) -> Result<EditorCommand, Fault> {
        let operation = Operation::parse(&self.op, &self.input);
        let command = operation.and_then(|operation| operation.read(around));
        command.map_err(|fault| fault.inside("input"))
    }

    fn write(model: &EditorCommand) -> Self {
        let (op, input) = Operation::write(model).print();
        Self { op, input }
    }
}

operations! {
    /// Группа команд.
    GroupOperation {
        /// Выполняет команды как одну. Пакет и так применяется целиком; группа нужна, когда команды только двигают
        /// клипы: переходы и предметы между ними ищут своё место после последней, а не после каждой.
        "edit.group" Group {
            commands: Vec<Nested>,
        }
        refuses [CLIP_NOT_FOUND, OPERATION_UNKNOWN, TIME_NEGATIVE, TRACK_LOCKED, TRACK_NOT_FOUND, TRACK_WRONG_KIND]
        example { "commands": [
            { "op": "clip.move", "input": { "clip": "clip:5", "to": "track:3", "start": "1s" } },
            { "op": "clip.move", "input": { "clip": "clip:14", "to": "track:3", "start": "30s" } }
        ] };
    }
}
