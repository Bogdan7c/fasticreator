//! Поля `effect.toml` как они записаны. Смысл проверяют соседние модули.
use property::description::KnobFields;
use serde::Deserialize;
use std::collections::BTreeMap;
use toml::{Spanned, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EffectFields {
    pub format_version: u32,
    pub id: String,
    pub name: String,
    pub about: String,
    pub category: String,
    #[serde(default)]
    pub applies_to: TargetField,
    #[serde(default)]
    pub tags: Vec<String>,
    pub version: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    #[serde(default, rename = "knob")]
    pub knobs: Vec<Spanned<KnobFields>>,
    #[serde(default, rename = "pass")]
    pub passes: Vec<Spanned<PassFields>>,
    /// Файл, который видят все шейдеры эффекта: общие структуры и функции.
    pub shared: Option<String>,
    pub steps_per_second: Option<u32>,
    /// Имя ручки в секундах.
    pub warm_up: Option<String>,
    #[serde(default, rename = "memory")]
    pub memories: Vec<Spanned<MemoryFields>>,
    #[serde(default, rename = "step")]
    pub steps: Vec<Spanned<StepFields>>,
    #[serde(default)]
    pub tile: TileFields,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct TileFields {
    #[serde(default)]
    pub scene: SceneField,
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
    /// Показать слева картинку без эффекта.
    #[serde(default)]
    pub compare: bool,
    /// На какой доле пути показать переход.
    pub progress: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub(super) enum SceneField {
    #[default]
    Landscape,
    GreenScreen,
    Grain,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PassFields {
    pub id: Option<String>,
    /// Что за работа: `draw` — картинка целиком, `quads` — по прямоугольнику на каждое место памяти.
    pub stage: Option<String>,
    pub shader: String,
    /// Картинка, с которой проход начинает; у `quads` — память, места которой он рисует.
    pub over: Option<String>,
    pub canvas: Option<CanvasField>,
    #[serde(default)]
    pub with: Vec<String>,
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
    #[serde(default)]
    pub when: BTreeMap<String, Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MemoryFields {
    pub id: String,
    /// Тип одного места.
    pub of: String,
    /// У списка — сколько мест, у сетки — сколько рядов.
    pub count: Option<CountField>,
    pub rows: Option<CountField>,
    /// Держать рядом прежнюю копию.
    #[serde(default)]
    pub turns: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StepFields {
    pub shader: String,
    pub over: String,
    pub repeat: Option<CountField>,
    #[serde(default)]
    pub turn: Vec<String>,
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
    #[serde(default)]
    pub when: BTreeMap<String, Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum CountField {
    Fixed(u32),
    Knob { knob: String, most: u32 },
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum CanvasField {
    Share(f64),
    Within { knob: String, most: f64 },
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum TargetField {
    #[default]
    Picture,
    Sound,
    /// Склейка двух клипов: эффект — переход.
    Cut,
}
