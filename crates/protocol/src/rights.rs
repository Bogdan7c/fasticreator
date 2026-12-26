//! Права. Решает ядро по проверенному подключению; здесь только слова, которыми о них говорят.
use crate::VariantId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Right {
    /// Структура проекта, свойства, состояние работ.
    ReadProject,
    /// Тексты титров и речи, ячейки таблиц, названия и пути файлов.
    ReadContent,
    ReadFrames,
    ReadSound,
    /// Исходные файлы целиком.
    ReadSources,
    ReadSettings,
    /// Счётчики и причины задержек.
    ReadTelemetry,
    /// Промежуточные картинки и буферы, полный журнал.
    ReadDeep,
    /// Завести свой вариант и править его.
    EditOwnVariant,
    /// Править чужой вариант, в том числе главный.
    EditDirectly,
    Merge,
    SaveProject,
    Export,
    ControlPlayback,
    ChangeSettings,
    /// Профилирование, бюджеты, переключение алгоритмов, пробные рендеры, очистка кеша.
    Engineering,
    /// Собрать и испытать чужой шейдер.
    CompileShaders,
    ReadFiles,
    WriteFiles,
    /// Скачивание моделей и любое другое обращение наружу.
    Network,
    Microphone,
    /// Запуск внешних программ и расширений.
    RunPrograms,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// Не названное не разрешено.
    #[default]
    Deny,
    Ask,
    Allow,
}

/// Где право действует. Пустой список — нигде не ограничено этим признаком.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Scope {
    pub variants: Vec<VariantId>,
    /// Папки, внутри которых можно читать или писать. Пути сверяются после раскрытия ссылок.
    pub folders: Vec<String>,
    /// Сколько байт можно отдать за всё время доступа.
    pub most_bytes: Option<u64>,
    /// Секунды от начала 1970 года, после которых права нет.
    pub until: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub right: Right,
    pub decision: Decision,
    #[serde(default)]
    pub scope: Scope,
}
