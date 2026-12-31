//! Долгая работа: разбор файла, расчёт физики, экспорт, скачивание.
use crate::{ClientId, JobId, OperationId, Refusal, Revision, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    /// Впрок, когда больше нечего делать.
    Idle,
    Background,
    /// Человек ждёт ответа.
    Interactive,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum JobState {
    /// Стоит в очереди. `ahead` — сколько работ раньше неё, если это известно.
    Queued {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ahead: Option<u32>,
    },
    Running {
        /// Доля от нуля до единицы. `None` — работа не знает, сколько осталось.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<f32>,
    },
    /// Уступает место показу.
    Paused,
    /// Ставит готовое на место. Остановить можно и теперь: то, что уже встаёт, останется, а остального не сделают.
    Publishing {
        /// Какой доля была перед этим.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<f32>,
    },
    /// Велено остановиться, но исполнитель этого ещё не подтвердил: память и видеокарта пока заняты.
    Stopping,
    Done {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
    },
    /// Работа закончилась, но её вход с тех пор изменился: результат не применён.
    Outdated,
    Failed {
        refusal: Refusal,
    },
    Cancelled,
}

impl JobState {
    pub const fn is_over(&self) -> bool {
        matches!(
            self,
            Self::Done { .. } | Self::Outdated | Self::Failed { .. } | Self::Cancelled
        )
    }
}

/// Версии входов по их именам: «media:7», «catalog». Результат годится, только пока все они прежние.
pub type InputVersions = BTreeMap<String, u64>;

/// Сколько работе можно занять. `None` — предела нет.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JobLimits {
    /// Время счёта. Ожидание в очереди и пауза в него не входят.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
    /// Сколько ей можно молчать: ни доли, ни другого признака жизни. Долгой работе это не мешает, а зависшую останавливают.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silent_ms: Option<u64>,
}

/// Сколько работа уже заняла.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JobCost {
    pub run_ms: u64,
    /// Наибольшее из названного исполнителем.
    pub memory_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Job {
    pub id: JobId,
    /// Семантическое имя: «media.probe», «physics.solve», «export.video».
    pub kind: String,
    /// `None` — завело само ядро.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<ClientId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<OperationId>,
    /// Версия, для которой работают. `None` — работа не зависит от документа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<JobInput>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub versions: InputVersions,
    /// Без чего эта работа не начнётся.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<JobId>,
    pub priority: Priority,
    pub can_cancel: bool,
    /// Доделывается ли она, когда заказчик отключился.
    pub outlives_client: bool,
    #[serde(default)]
    pub limits: JobLimits,
    #[serde(default)]
    pub cost: JobCost,
    #[serde(flatten)]
    pub state: JobState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JobInput {
    pub variant: VariantId,
    pub revision: Revision,
}
