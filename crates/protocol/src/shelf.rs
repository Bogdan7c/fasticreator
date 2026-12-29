//! Личные полки человека: то, что он сохранил для всех своих проектов. Здесь только их имена и имена лежащего на них; что с полкой
//! можно делать, говорит сама программа.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ShelfName {
    /// Наборы настроек эффектов.
    EffectPresets,
    /// Плавности.
    Curves,
    /// Виды титров.
    TitleStyles,
    /// Свои эффекты: папки с описанием и шейдерами.
    Effects,
    /// Таблицы цвета.
    Luts,
    /// Шаблоны графики.
    Templates,
    /// Шрифты, добавленные файлом.
    Fonts,
}

impl ShelfName {
    pub const ALL: [Self; 7] = [
        Self::EffectPresets,
        Self::Curves,
        Self::TitleStyles,
        Self::Effects,
        Self::Luts,
        Self::Templates,
        Self::Fonts,
    ];
}

/// Имя вещи на полке. Вместе с именем полки оно указывает ровно на одну вещь.
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
pub struct ShelfItem {
    /// Чей это набор настроек. Есть только у наборов: у двух эффектов они могут зваться одинаково.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
    pub name: String,
}
