//! Незаконченные записи голоса: `voice.find_unfinished` находит их, `voice.restore` делает обычными.
//!
//! Такой файл остаётся, когда программа упала, систему выключили или диск не дал дописать. Сказанное в нём цело. В проект он сам не ложится: вернуть его или нет, решает человек, а
//! возвращённый ввозят, как любой файл.
use super::files_input::NamedFile;
use crate::{
    model::{knowledge::Knowledge, project::Project},
    session::works::{
        craft::{About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife},
        underway::Underway,
    },
};
use kernel::reasons;
use media_engine::{
    error::EngineError,
    recording::{Unfinished, restore, unfinished_in},
};
use protocol::{ActsOn, HistoryEffect, Priority, Refusal, RefusalCode, Right, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::time::UNIX_EPOCH;

pub const FIND: &str = "voice.find_unfinished";
pub const RESTORE: &str = "voice.restore";

const FOLDERS: &str = "folders";
const FILE: &str = "file";
const FOUND: &str = "found";

/// Незаконченная запись глазами того, кто просил.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FoundVoice {
    /// Полный путь.
    pub file: String,
    /// Сколько в ней звука, в секундах.
    pub seconds: f64,
    /// Когда в неё писали последний раз: секунды от начала 1970 года.
    pub written_at: u64,
}

impl FoundVoice {
    fn of(own: &Unfinished) -> Self {
        let written_at = own.written_at.duration_since(UNIX_EPOCH);
        Self {
            file: own.path.to_string_lossy().into_owned(),
            seconds: own.length.as_secs_f64(),
            written_at: written_at.map_or(0, |passed| passed.as_secs()),
        }
    }
}

/// Найденное из рассказа о работе.
pub fn found_in(told: Option<&Value>) -> Vec<FoundVoice> {
    let found = told.and_then(|told| told.get(FOUND));
    let found = found.cloned().unwrap_or_default();
    serde_json::from_value(found).unwrap_or_default()
}

/// Куда лёг возвращённый файл.
pub fn restored_in(told: Option<&Value>) -> Option<String> {
    Some(told?.get(FILE)?.as_str()?.to_owned())
}

/// Диск отказал. Слова системы остаются здесь: в них бывают и чужие пути.
fn refused(error: &EngineError) -> Refusal {
    eprintln!("Незаконченная запись голоса: {error}");
    crate::engine::ports::input::engine_failed(error)
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindInput {
    /// Полные пути папок. Записи проекта лежат в «Voice recordings» рядом с его файлом.
    folders: Vec<String>,
}

impl FindInput {
    pub const fn of(folders: Vec<String>) -> Self {
        Self { folders }
    }
}

pub(super) struct FindUnfinished;

impl Craft for FindUnfinished {
    type Input = FindInput;
    type Errand = FindInput;

    fn described(&self) -> Described {
        Described {
            id: FIND,
            summary: "Ищет в этих папках записи голоса, которые никто не дописал: программа упала или погас свет. Идущую прямо сейчас не называет, папки нет — нет и записей. Итог — `found`, \
                      последние первыми: `file`, сколько в нём `seconds` звука и `written_at`. Файлов не меняет: обычной запись делает `voice.restore`.",
            doing: "Looking for unfinished recordings",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Beside,
            rights: &[Right::Microphone, Right::ReadFiles],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[reasons::ENGINE_FAILED],
        }
    }

    fn order(&self, input: FindInput, _: &Asking<'_>) -> Result<Ordered<FindInput>, Refusal> {
        if input.folders.is_empty() {
            return Err(Refusal::new(RefusalCode::Malformed).in_field(FOLDERS));
        }
        Ok(beside(input))
    }

    fn inputs(&self, _: &FindInput, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("записи лежат на диске, и до проекта им дела нет")
    }

    fn make(&self, input: &FindInput, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let mut found = Vec::new();
        for folder in &input.folders {
            underway.step();
            let real = underway.enter(Right::ReadFiles, folder)?;
            let own = unfinished_in(real.as_path()).map_err(|error| refused(&error))?;
            found.extend(own.iter().map(FoundVoice::of));
        }
        found.sort_by_key(|own| std::cmp::Reverse(own.written_at));
        Ok(Made::told(Map::from_iter([(
            FOUND.to_owned(),
            json!(found),
        )])))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreInput {
    /// Полный путь незаконченной записи, как его назвал `voice.find_unfinished`.
    file: String,
}

impl RestoreInput {
    pub const fn of(file: String) -> Self {
        Self { file }
    }
}

pub(super) struct Restore;

impl Craft for Restore {
    type Input = RestoreInput;
    type Errand = NamedFile;

    fn described(&self) -> Described {
        Described {
            id: RESTORE,
            summary: "Делает незаконченную запись голоса обычным файлом: чинит заголовок по тому звуку, который в ней есть, и даёт постоянное имя. Чужого файла не заменяет. Итог — `file`, \
                      новый путь; в проект его кладёт `media.import`.",
            doing: "Restoring a recording",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Beside,
            rights: &[Right::Microphone, Right::WriteFiles],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[reasons::ENGINE_FAILED, reasons::MEDIA_FILE_MISSING],
        }
    }

    fn order(&self, input: RestoreInput, _: &Asking<'_>) -> Result<Ordered<NamedFile>, Refusal> {
        Ok(beside(NamedFile(input.file)))
    }

    fn inputs(&self, _: &NamedFile, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none("запись лежит на диске, и до проекта ей дела нет")
    }

    fn make(&self, file: &NamedFile, underway: &Underway<'_>) -> Result<Made, Refusal> {
        underway.step();
        let real = underway.enter(Right::WriteFiles, &file.0)?;
        let restored = restore(real.as_path()).map_err(|error| refused(&error))?;
        let told = json!(restored.to_string_lossy());
        Ok(Made::told(Map::from_iter([(FILE.to_owned(), told)])))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::works::proof::Trial::Beside
    }
}

/// Просьба, которой нет дела до проекта.
fn beside<Errand>(errand: Errand) -> Ordered<Errand> {
    Ordered {
        errand,
        about: None,
        answer: Map::new(),
        priority: Priority::Interactive,
    }
}
