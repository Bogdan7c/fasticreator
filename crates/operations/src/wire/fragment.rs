//! Скопированный кусок монтажа: клипы документа по именам или запись, сделанная раньше.
use super::{Around, Wire, ids::ClipRef};
use crate::{fault::Fault, refusals};
use document::{
    model::project::ClipClipboard,
    project_file::{WriteError, decode_fragment, encode_fragment},
};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;

/// Запись в формате файла проекта. Её делает и читает сама программа, клиент только носит.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Json(pub Value);

impl Json {
    pub(crate) fn bytes(&self) -> Vec<u8> {
        self.0.to_string().into_bytes()
    }

    /// Записать документ не вышло бы, только если в нём не число: модель таких не принимает. Тогда вместо записи —
    /// `null`, и прочитать её обратно нельзя.
    pub(crate) fn of(written: Result<Vec<u8>, WriteError>) -> Self {
        let bytes = written.unwrap_or_default();
        Self(serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }
}

impl JsonSchema for Json {
    fn schema_name() -> Cow<'static, str> {
        "ProjectRecord".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Запись в формате файла проекта. Её делает и читает сама программа.",
            "type": "object",
            // Внутри могут лежать и пути к файлам, и код эффектов, и тексты.
            "x-content": true,
            "x-rights": ["read_files", "compile_shaders"],
        })
    }
}

/// Кусок монтажа.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["clipboard.empty", "record.broken", "record.too_new"]))]
pub enum Fragment {
    /// Клипы открытого монтажа, какими их застанет команда.
    CopyOf(Vec<ClipRef>),
    /// Кусок, записанный раньше: сами клипы могли с тех пор измениться или исчезнуть.
    Recorded(Json),
}

impl Wire for Fragment {
    type Model = ClipClipboard;

    fn read(self, around: &Around<'_>) -> Result<ClipClipboard, Fault> {
        match self {
            Self::CopyOf(clips) => {
                let clips = clips.read(around);
                let copied = clips.and_then(|clips| {
                    let copied = around.project.copy_clip_fragment(&clips);
                    copied.map_err(refusals::fault_of_clip)
                });
                copied.map_err(|fault| fault.inside("copy_of"))
            }
            Self::Recorded(record) => {
                let read = decode_fragment(&record.bytes());
                read.map_err(|error| refusals::fault_of_load(&error).inside("recorded"))
            }
        }
    }

    fn write(model: &ClipClipboard) -> Self {
        Self::Recorded(Json::of(encode_fragment(model)))
    }
}
