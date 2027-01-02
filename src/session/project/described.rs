//! Описание действий с файлом проекта: их имена, входы и права.
use super::{NotKept, Unsaved};
use crate::project_file::{LoadError, WriteError};
use kernel::{WorkVersion, reasons};
use operations::Access;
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
    Save,
    KeepCopy,
}

impl UnsavedInput {
    /// То же вместе с версией работы, которую видели, когда соглашались.
    pub const fn with(self, work: Option<WorkVersion>) -> Unsaved {
        match self {
            Self::Refuse => Unsaved::Refuse,
            Self::Discard => Unsaved::Discard(work),
            Self::Save => Unsaved::Save,
            Self::KeepCopy => Unsaved::KeepCopy,
        }
    }

    /// Какое право нужно сверх обычных: сберечь работу — значит записать её на диск.
    pub fn needs(self) -> Option<Access> {
        match self {
            Self::Refuse | Self::Discard => None,
            Self::Save | Self::KeepCopy => Some(Access::from(Right::SaveProject)),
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

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct OpenInput {
    path: Option<String>,
    copy: Option<WhichCopy>,
    pub unsaved: UnsavedInput,
    /// Версия работы, которую видели, соглашаясь её потерять.
    pub work: Option<WorkVersion>,
}

/// Которую из оставшихся копий.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum WhichCopy {
    Newest,
}

/// Что открыть.
#[derive(Clone, Copy, Debug)]
pub(super) enum Source<'a> {
    File(&'a str),
    /// Самую свежую копию работы, которую в прошлый раз не успели записать в свой файл.
    NewestCopy,
}

impl OpenInput {
    /// Файл или копия: одно из двух.
    pub fn source(&self) -> Result<Source<'_>, Refusal> {
        match (&self.path, self.copy) {
            (Some(path), None) => Ok(Source::File(path)),
            (None, Some(WhichCopy::Newest)) => Ok(Source::NewestCopy),
            (None, None) | (Some(_), Some(_)) => {
                let refusal =
                    Refusal::new(RefusalCode::Malformed).because(reasons::MESSAGE_MALFORMED);
                Err(refusal
                    .in_field("path")
                    .with("why", "name either path or copy"))
            }
        }
    }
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

/// Почему с открытым проектом не расстались: его не вышло ни сберечь, ни сменить.
const WHEN_PARTING: &[&str] = &[
    reasons::PROJECT_UNSAVED,
    reasons::PROJECT_REPLACED,
    reasons::PROJECT_NOT_NAMED,
    reasons::FILE_BUSY,
    reasons::FILE_CHANGED_OUTSIDE,
    reasons::FILE_OPEN_ELSEWHERE,
    reasons::FILE_LOCK_UNREADABLE,
    reasons::FILE_NOT_WRITTEN,
    reasons::WINDOW_BUSY,
];

pub(super) fn all() -> Vec<Capability> {
    let unsaved = json!({
        "enum": ["refuse", "discard", "save", "keep_copy"],
        "default": "refuse",
        "description": "Что делать с работой, которой нет в файле: отказать; потерять (вместе с work); сперва записать в свой файл; \
                        отложить копией — где она лежит, скажет kept_copy в ответе, а если проект не сменился — в отказе. Для двух последних нужно право save_project.",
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
            json!({
                "path": path,
                "copy": {
                    "enum": ["newest"],
                    "description": "Вместо path: самая свежая копия работы, которую в прошлый раз не успели записать в свой файл.",
                },
                "unsaved": unsaved.clone(),
                "work": work.clone(),
            }),
            // Нужно одно из двух, path или copy: словарь входов такого не выражает, и недостающее называет отказ.
            &[],
            &[Right::EditDirectly, Right::ReadFiles],
            &[
                &[reasons::FILE_NOT_READ, reasons::PROJECT_NO_KEPT_COPY],
                WHEN_PARTING,
            ]
            .concat(),
        )),
        replacing(action(
            NEW,
            "Начинает новый проект вместо нынешнего.",
            json!({ "unsaved": unsaved, "work": work }),
            &[],
            &[Right::EditDirectly],
            WHEN_PARTING,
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
        // Расставаясь, работу могут попросить сберечь: тогда нужно и право на сохранение.
        rights_by_input: vec![Right::SaveProject],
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
        rights_by_input: Vec::new(),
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
        WriteError::NotConfirmed { kind, .. } => {
            format!("written, but the disk did not confirm it: {kind}")
        }
        WriteError::NoLongerWanted { .. } => "the disk answered too late".to_owned(),
        WriteError::PlaceIsGone { .. } => "the disk it was on is not connected".to_owned(),
    }
}

pub(super) fn why_not_kept(why: &NotKept) -> String {
    match why {
        NotKept::Disk(kind) => kind.to_string(),
        NotKept::File(error) => why_not_written(error),
        NotKept::TooSlow => "the disk does not answer".to_owned(),
        NotKept::NoPlace => "there is no folder to keep it in".to_owned(),
        NotKept::Outdated => "newer work is already kept".to_owned(),
    }
}

pub(super) fn why_not_read(error: &LoadError) -> String {
    match error {
        LoadError::Read { kind, .. } => kind.to_string(),
        LoadError::Malformed { line, column, .. } => format!("broken at {line}:{column}"),
        LoadError::NotAProjectFile { .. } => "not a project file".to_owned(),
        LoadError::NotTheChosen { .. } => "another project lies there now".to_owned(),
        LoadError::ChosenIsGone { .. } => "the copy is gone".to_owned(),
        LoadError::UnsupportedVersion { found, supported } => {
            format!("version {found}, this program reads up to {supported}")
        }
        LoadError::TooManyVariants { found, most } => {
            format!("{found} variants, this program reads up to {most}")
        }
        _ => "the project inside is damaged".to_owned(),
    }
}
