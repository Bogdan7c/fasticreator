//! Описание действий с файлом проекта: их имена, входы и права.
use super::Unsaved;
use crate::project_file::{LoadError, WriteError};
use kernel::{WorkVersion, reasons};
use protocol::{
    ActsOn, Capability, CapabilityKind, HistoryEffect, ProjectOpened, ProjectSaved, Refusal,
    RefusalCode, Right, Value, output_schema,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;

pub(super) const SAVE: &str = "project.save";
pub(super) const SAVE_AS: &str = "project.save_as";
pub(super) const OPEN: &str = "project.open";
pub(super) const NEW: &str = "project.new";

/// Что делать с работой, которой нет в файле, — словом из просьбы.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum UnsavedInput {
    #[default]
    Refuse,
    Discard,
}

impl UnsavedInput {
    /// То же вместе с версией работы, которую видели, когда соглашались.
    pub const fn with(self, work: Option<WorkVersion>) -> Unsaved {
        match self {
            Self::Refuse => Unsaved::Refuse,
            Self::Discard => Unsaved::Discard(work),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum IfExists {
    #[default]
    Refuse,
    Replace,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SaveAsInput {
    pub path: String,
    #[serde(default)]
    pub if_exists: IfExists,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OpenInput {
    pub path: String,
    #[serde(default)]
    pub unsaved: UnsavedInput,
    /// Версия работы, которую видели, соглашаясь её потерять.
    #[serde(default)]
    pub work: Option<WorkVersion>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct NewInput {
    pub unsaved: UnsavedInput,
    pub work: Option<WorkVersion>,
}

/// Вход действия. Действию без условий входа не присылают.
pub(super) fn read<T: DeserializeOwned>(input: &Value) -> Result<T, Refusal> {
    let nothing = json!({});
    let input = if input.is_null() { &nothing } else { input };
    T::deserialize(input).map_err(|error| {
        let refusal = Refusal::new(RefusalCode::Malformed).because(reasons::MESSAGE_MALFORMED);
        refusal.in_field("input").with("why", error.to_string())
    })
}

pub(super) fn all() -> Vec<Capability> {
    let unsaved = json!({
        "enum": ["refuse", "discard"],
        "default": "refuse",
        "description": "Что делать с работой, которой нет в файле.",
    });
    let work = json!({
        "type": "integer",
        "minimum": 0,
        "description": "Версия работы из situation: вместе с unsaved = discard говорит, что именно согласны потерять.",
    });
    let path = json!({ "type": "string", "description": "Полный путь к файлу .fcreator." });
    vec![
        saving(action(
            SAVE,
            "Записывает проект в его файл. Чужой записи на его месте не затирает.",
            json!({}),
            &[],
            &[Right::SaveProject],
            &[
                reasons::PROJECT_NOT_NAMED,
                reasons::PROJECT_REPLACED,
                reasons::FILE_BUSY,
                reasons::FILE_CHANGED_OUTSIDE,
                reasons::FILE_OPEN_ELSEWHERE,
                reasons::FILE_LOCK_UNREADABLE,
                reasons::FILE_NOT_WRITTEN,
            ],
        )),
        saving(action(
            SAVE_AS,
            "Записывает проект в другой файл, и дальше он живёт там.",
            json!({
                "path": path.clone(),
                "if_exists": { "enum": ["refuse", "replace"], "default": "refuse" },
            }),
            &["path"],
            &[Right::SaveProject, Right::WriteFiles],
            &[
                reasons::PROJECT_REPLACED,
                reasons::FILE_WRONG_NAME,
                reasons::FILE_EXISTS,
                reasons::FILE_BUSY,
                reasons::FILE_CHANGED_OUTSIDE,
                reasons::FILE_OPEN_ELSEWHERE,
                reasons::FILE_LOCK_UNREADABLE,
                reasons::FILE_NOT_WRITTEN,
            ],
        )),
        replacing(action(
            OPEN,
            "Открывает другой проект вместо нынешнего.",
            json!({ "path": path, "unsaved": unsaved.clone(), "work": work.clone() }),
            &["path"],
            &[Right::EditDirectly, Right::ReadFiles],
            &[
                reasons::PROJECT_UNSAVED,
                reasons::PROJECT_REPLACED,
                reasons::FILE_NOT_READ,
                reasons::WINDOW_BUSY,
            ],
        )),
        replacing(action(
            NEW,
            "Начинает новый проект вместо нынешнего.",
            json!({ "unsaved": unsaved, "work": work }),
            &[],
            &[Right::EditDirectly],
            &[
                reasons::PROJECT_UNSAVED,
                reasons::PROJECT_REPLACED,
                reasons::WINDOW_BUSY,
            ],
        )),
    ]
}

/// Запись отвечает тем, под какой личностью проект открыт теперь. `null` — пока писали, открыли другой.
fn saving(action: Capability) -> Capability {
    Capability {
        output: output_schema::<Option<ProjectSaved>>(),
        ..action
    }
}

/// Действие, после которого открыт другой проект, отвечает тем, что открылось.
fn replacing(action: Capability) -> Capability {
    Capability {
        output: output_schema::<ProjectOpened>(),
        ..action
    }
}

fn action(
    id: &str,
    summary: &str,
    properties: Value,
    required: &[&str],
    rights: &[Right],
    refusals: &[&str],
) -> Capability {
    Capability {
        id: id.to_owned(),
        kind: CapabilityKind::Action,
        summary: summary.to_owned(),
        input: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
        output: json!({ "type": "null" }),
        rights: rights.to_vec(),
        // Файл у веток один, и открывают проект тоже целиком.
        acts_on: ActsOn::Whole,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: refusals.iter().map(|name| (*name).to_owned()).collect(),
    }
}

/// Слова для того, кто пишет клиента: свои для человека подбирает окно.
pub(super) fn why_not_written(error: &WriteError) -> String {
    match error {
        WriteError::Write { kind, .. } => kind.to_string(),
        WriteError::NotSerializable { message } => message.clone(),
        WriteError::TooManyVariants { found, most } => {
            format!("{found} variants, a file holds up to {most}")
        }
        // У этих двух причины свои, и сюда они не доходят.
        WriteError::Changed { .. } => "changed by another program".to_owned(),
        WriteError::PlaceTaken { .. } => "the place is taken".to_owned(),
    }
}

pub(super) fn why_not_read(error: &LoadError) -> String {
    match error {
        LoadError::Read { kind, .. } => kind.to_string(),
        LoadError::Malformed { line, column, .. } => format!("broken at {line}:{column}"),
        LoadError::NotAProjectFile { .. } => "not a project file".to_owned(),
        LoadError::UnsupportedVersion { found, supported } => {
            format!("version {found}, this program reads up to {supported}")
        }
        LoadError::TooManyVariants { found, most } => {
            format!("{found} variants, this program reads up to {most}")
        }
        _ => "the project inside is damaged".to_owned(),
    }
}
