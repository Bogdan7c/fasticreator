//! Права. Решает ядро по проверенному подключению; здесь только слова, которыми о них говорят.
use crate::{ClientId, ProjectId, QuestionId, VariantId};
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
    /// Класть на личные полки человека, переименовывать и убирать: свои эффекты и их наборы, плавности, стили титров, шаблоны,
    /// таблицы цвета, шрифты. Видно их и с правом на содержимое.
    ChangeShelves,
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

impl Right {
    /// Все права: полный набор владельца и список для окна настроек.
    pub const ALL: &'static [Self] = &[
        Self::ReadProject,
        Self::ReadContent,
        Self::ReadFrames,
        Self::ReadSound,
        Self::ReadSources,
        Self::ReadSettings,
        Self::ReadTelemetry,
        Self::ReadDeep,
        Self::EditOwnVariant,
        Self::EditDirectly,
        Self::Merge,
        Self::SaveProject,
        Self::Export,
        Self::ControlPlayback,
        Self::ChangeSettings,
        Self::ChangeShelves,
        Self::Engineering,
        Self::CompileShaders,
        Self::ReadFiles,
        Self::WriteFiles,
        Self::Network,
        Self::Microphone,
        Self::RunPrograms,
    ];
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
    /// Проект, из которого эти варианты: под тем же номером в другом лежит чужая работа. Не назван — разрешение открывает из них
    /// один главный, он есть в каждом проекте, а запрет и вопрос действуют везде.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// Папки, внутри которых можно читать или писать. Пути сверяются после раскрытия ссылок.
    pub folders: Vec<String>,
    /// Сколько байт можно отдать всего. Счёт общий на коннектор: ни новое подключение, ни правка выдачи его не
    /// обнуляют. Отданное, пока предела не было, в него не входит.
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

/// Что владелец решил об одном подключении поверх прав его коннектора. Клиент такого о себе сказать не может: в языке нет
/// такой просьбы.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClientRule {
    /// Как у коннектора.
    #[default]
    AsConnector,
    /// Спрашивать, даже если коннектору можно и так.
    Ask,
    Deny,
    /// Можно, пока он не отключится.
    AllowWhileHere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuledRight {
    pub right: Right,
    pub rule: ClientRule,
}

/// Чего клиент просит у владельца. Владелец решает ровно об этом: ответ не открывает ни соседней папки, ни
/// другого варианта.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Question {
    pub id: QuestionId,
    pub client: ClientId,
    pub right: Right,
    /// Ради чего спрашивают: действие или чтение по имени. Согласие «один раз» достаётся только ему и тому же входу.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<VariantId>,
    /// Файл или папка после раскрытия ссылок.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Сколько байт уйдёт клиенту. Ноль — дело не в них.
    #[serde(default)]
    pub bytes: u64,
    pub expires_in_ms: u64,
}
